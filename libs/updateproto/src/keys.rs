//! Verejne klice aktualizaci (soubor `update-keys` v initfs). Overuje se
//! vzdy klici bezici verze, nikdy klicem z nove verze.
//!
//! ```toml
//! [[key]]
//! id = "vyvoj-pc-2026-11"
//! public = "3b6a27bc..."   # 32 B Ed25519 jako hex
//! ```

use alloc::string::String;
use alloc::vec::Vec;

use crate::Reject;
use crate::limits::KEYS_MAX;
use crate::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub id: String,
    pub public: [u8; 32],
}

/// Seznam klicu (prazdny = system aktualizace odmitne).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys(pub Vec<Key>);

impl Keys {
    pub fn parse(bytes: &[u8]) -> Result<Self, Reject> {
        let doc = text::parse(bytes, "key", KEYS_MAX)?;
        if !doc.top.0.is_empty() {
            return Err(Reject::Syntax);
        }
        let mut keys = Vec::new();
        for t in &doc.items {
            t.only(&["id", "public"])?;
            let id = String::from(t.str("id")?);
            if id.is_empty() || keys.iter().any(|k: &Key| k.id == id) {
                return Err(Reject::Syntax);
            }
            keys.push(Key { id, public: text::unhex::<32>(t.str("public")?)? });
        }
        Ok(Keys(keys))
    }

    pub fn find(&self, id: &str) -> Option<&Key> {
        self.0.iter().find(|k| k.id == id)
    }

    /// Text souboru `update-keys` (xtask).
    pub fn to_text(&self) -> String {
        let mut s = String::from("# Verejne klice aktualizaci systemu (docs/cs/aktualizace.md)\n");
        for k in &self.0 {
            s.push_str(&alloc::format!("\n[[key]]\nid = \"{}\"\npublic = \"{}\"\n", k.id, text::hex(&k.public)));
        }
        s
    }
}
