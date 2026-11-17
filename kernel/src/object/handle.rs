//! Tabulka handlu procesu.
//!
//! Handle je 32bitova hodnota: dolnich 20 bitu = index + 1, hornich 12 bitu
//! = generace slotu. Generace se pri zavreni zvysi, takze stary handle po
//! znovupouziti slotu neukazuje na cizi objekt. Slot, ktery vycerpal vsechny
//! generace, se uz nikdy nepouzije (generace by pretekla a stary handle by
//! zacal znovu platit). Hodnota 0 neni nikdy platna.
//!
//! Sloty lezi v dvouurovnovem poli (bloky po 4 KiB, bez velkych souvislych
//! alokaci) a volne sloty tvori seznam uvnitr slotu. Kazdy novy slot se
//! strhne z rozpoctu jadra jobu procesu; sloty se nevraci (znovu se
//! pouziji), uvolni se az s tabulkou.

use alloc::sync::Arc;

use super::job::Charge;
use super::{Error, KernelObject, Rights};
use crate::mm::chunked::ChunkedVec;

const INDEX_BITS: u32 = 20;
const GENERATION_BITS: u32 = 32 - INDEX_BITS;
const MAX_GENERATION: u16 = (1 << GENERATION_BITS) - 1;
const MAX_HANDLES: usize = (1 << INDEX_BITS) - 1;

pub use abi::Handle;

fn make_handle(index: usize, generation: u16) -> Handle {
    Handle(((generation as u32) << INDEX_BITS) | (index as u32 + 1))
}

fn index_of(h: Handle) -> Option<usize> {
    (h.0 & ((1 << INDEX_BITS) - 1))
        .checked_sub(1)
        .map(|i| i as usize)
}

fn generation_of(h: Handle) -> u16 {
    (h.0 >> INDEX_BITS) as u16
}

struct Entry {
    object: Arc<dyn KernelObject>,
    rights: Rights,
}

struct Slot {
    generation: u16,
    /// Dalsi volny slot (index + 1, 0 = konec seznamu), plati jen pro volny slot.
    next_free: u32,
    entry: Option<Entry>,
}

/// Pamet jadra za jeden slot.
const SLOT_COST: u64 = core::mem::size_of::<Slot>() as u64;

#[derive(Default)]
pub struct HandleTable {
    slots: ChunkedVec<Slot>,
    /// Prvni volny slot (index + 1, 0 = zadny).
    free_head: u32,
    /// Strzeni za sloty (rozpocet jadra jobu procesu).
    charge: Charge,
}

impl HandleTable {
    /// Prazdna tabulka; sloty se strhavaji pres `charge` (0 B z rozpoctu
    /// jadra jobu procesu, nebo `Charge::none()`).
    pub fn new(charge: Charge) -> Self {
        Self {
            slots: ChunkedVec::new(),
            free_head: 0,
            charge,
        }
    }

    /// Objekty za vsemi platnymi handly.
    pub fn objects(&self) -> impl Iterator<Item = &Arc<dyn KernelObject>> {
        self.slots.iter().filter_map(|s| s.entry.as_ref().map(|e| &e.object))
    }

    /// Pocet slotu (obsazenych i volnych), pro testy.
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn insert(
        &mut self,
        object: Arc<dyn KernelObject>,
        rights: Rights,
    ) -> Result<Handle, Error> {
        // Objekty jadra (a jejich data) vznikaji na pozadani programu: kdyz
        // by volne pameti zbyla jen rezerva jadra, dalsi uz ne.
        if !crate::mm::phys::user_room(1) {
            return Err(Error::NoMemory);
        }
        let index = if self.free_head != 0 {
            let i = self.free_head as usize - 1;
            self.free_head = self.slots[i].next_free;
            i
        } else if self.slots.len() < MAX_HANDLES.min(abi::limits::PROCESS_MAX_HANDLES) {
            self.charge.grow(SLOT_COST)?;
            if let Err(e) = self.slots.push(Slot {
                generation: 0,
                next_free: 0,
                entry: None,
            }) {
                self.charge.shrink(SLOT_COST);
                return Err(e);
            }
            self.slots.len() - 1
        } else {
            return Err(Error::NoResources);
        };
        // Plot s pravem SIGNAL drzi obalku producenta (opusteni plotu).
        let object = super::fence::bind(object, rights);
        let slot = &mut self.slots[index];
        slot.entry = Some(Entry { object, rights });
        Ok(make_handle(index, slot.generation))
    }

    fn entry(&self, handle: Handle) -> Result<&Entry, Error> {
        let slot = index_of(handle)
            .and_then(|i| self.slots.get(i))
            .ok_or(Error::BadHandle)?;
        if slot.generation != generation_of(handle) {
            return Err(Error::BadHandle);
        }
        slot.entry.as_ref().ok_or(Error::BadHandle)
    }

    pub fn rights(&self, handle: Handle) -> Result<Rights, Error> {
        self.entry(handle).map(|e| e.rights)
    }

    /// Druh objektu a prava handlu (`HANDLE_INFO`).
    pub fn info(&self, handle: Handle) -> Result<(super::ObjectType, Rights), Error> {
        self.entry(handle).map(|e| (e.object.object_type(), e.rights))
    }

    /// Objekt za handlem, pokud handle ma vsechna prava `required`.
    pub fn get(&self, handle: Handle, required: Rights) -> Result<Arc<dyn KernelObject>, Error> {
        let entry = self.entry(handle)?;
        if !entry.rights.contains(required) {
            return Err(Error::AccessDenied);
        }
        Ok(entry.object.clone())
    }

    /// Jako `get`, ale navic overi typ objektu.
    pub fn get_as<T: KernelObject>(
        &self,
        handle: Handle,
        required: Rights,
    ) -> Result<Arc<T>, Error> {
        let object: Arc<dyn core::any::Any + Send + Sync> = self.get(handle, required)?;
        object.downcast::<T>().map_err(|_| Error::WrongType)
    }

    /// Novy handle na stejny objekt s pravy `rights`, ktera musi byt
    /// podmnozinou prav puvodniho handlu. Vyzaduje pravo DUPLICATE.
    pub fn duplicate(&mut self, handle: Handle, rights: Rights) -> Result<Handle, Error> {
        let entry = self.entry(handle)?;
        if !entry.rights.contains(Rights::DUPLICATE) || !entry.rights.contains(rights) {
            return Err(Error::AccessDenied);
        }
        let object = entry.object.clone();
        self.insert(object, rights)
    }

    pub fn close(&mut self, handle: Handle) -> Result<(), Error> {
        self.take(handle).map(|_| ())
    }

    /// Odebere handle z tabulky a vrati objekt s pravy (presun handlu
    /// jinam, napr. do zpravy kanalu).
    pub fn take(&mut self, handle: Handle) -> Result<(Arc<dyn KernelObject>, Rights), Error> {
        self.entry(handle)?;
        let index = index_of(handle).unwrap();
        let slot = &mut self.slots[index];
        let entry = slot.entry.take().unwrap();
        if slot.generation < MAX_GENERATION {
            slot.generation += 1;
            slot.next_free = self.free_head;
            self.free_head = index as u32 + 1;
        }
        // Jinak slot vyradime: zustane prazdny a uz se nepouzije.
        Ok((entry.object, entry.rights))
    }

    /// Overi handle a jeho prava bez odebrani.
    pub fn check(&self, handle: Handle, required: Rights) -> Result<(), Error> {
        self.get(handle, required).map(|_| ())
    }
}
