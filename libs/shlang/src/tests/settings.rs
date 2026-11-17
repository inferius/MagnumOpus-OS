//! Prikazy `settings` a `keyboard` (testovaci hostitel se zaznamem
//! pozadavku na sluzbu nastaveni).

use crate::eval::Interp;
use crate::host::{ActionRow, Fs, Host, SettingRow, SettingValue, SettingsOut, SettingsReq};
use crate::sig::Builtins;
use crate::value::Value;
use crate::vfs::mem::MemFs;

struct SetHost {
    fs: MemFs,
    calls: Vec<SettingsReq>,
    emitted: Vec<Value>,
}

impl Host for SetHost {
    fn fs(&mut self) -> &mut dyn Fs {
        &mut self.fs
    }
    fn emit(&mut self, value: Value) {
        self.emitted.push(value);
    }
    fn note(&mut self, _text: &str) {}
    fn now(&mut self) -> Option<i64> {
        Some(0)
    }
    fn sleep(&mut self, _ns: i64) {}
    fn interrupted(&mut self) -> bool {
        false
    }
    fn confirm(&mut self, _question: &str, _detail: &Value) -> bool {
        false
    }
    fn settings(&mut self, req: SettingsReq) -> Result<SettingsOut, abi::Error> {
        self.calls.push(req.clone());
        Ok(match req {
            SettingsReq::List => SettingsOut::Keys(vec![
                SettingRow {
                    key: "audio.volume".into(),
                    label: "Hlavní hlasitost".into(),
                    system: false,
                    writable: true,
                    kind: "int 0..100".into(),
                    options: Vec::new(),
                    value: Some(SettingValue::Int(60)),
                },
                SettingRow {
                    key: "keyboard.layout".into(),
                    label: "Rozložení klávesnice".into(),
                    system: true,
                    writable: true,
                    kind: "choice: us, cz".into(),
                    options: vec![("us".into(), "Anglická (US)".into()), ("cz".into(), "Česká (QWERTZ)".into())],
                    value: Some(SettingValue::Text("cz".into())),
                },
            ]),
            SettingsReq::Get(k) if k == "audio.volume" => SettingsOut::Value(SettingValue::Int(60)),
            SettingsReq::Get(_) => return Err(abi::Error::NotFound),
            SettingsReq::Set(_, v) => SettingsOut::Value(v),
            SettingsReq::Actions => SettingsOut::Actions(vec![ActionRow {
                id: "media.eject".into(),
                label: "Odpojit médium".into(),
                targets: vec![("KINGSTON".into(), "exFAT, volno 12,4 GB z 29,8 GB".into())],
            }]),
            SettingsReq::Invoke(..) => SettingsOut::Done,
        })
    }
}

fn run(line: &str) -> (SetHost, Result<(), String>) {
    let mut h = SetHost { fs: MemFs::new(), calls: Vec::new(), emitted: Vec::new() };
    h.fs.mkdir("/home").unwrap();
    let mut it = Interp::new(Box::new(Builtins), "/home");
    let r = it.run_line(&mut h, line).result.map(|_| ()).map_err(|e| e.code.clone());
    (h, r)
}

#[test]
fn settings_list_get_set() {
    let (h, r) = run("settings list | where scope == \"system\" | first");
    assert_eq!(r, Ok(()));
    let v = h.emitted.last().expect("vypis");
    assert_eq!(v.field("key"), Some(Value::str("keyboard.layout")));
    assert_eq!(v.field("value"), Some(Value::str("cz")));
    let (h, _) = run("settings get audio.volume");
    assert_eq!(h.calls, vec![SettingsReq::Get("audio.volume".into())]);
    assert_eq!(h.emitted.last(), Some(&Value::Int(60)));
    let (h, _) = run("settings set audio.volume 40");
    assert_eq!(h.calls, vec![SettingsReq::Set("audio.volume".into(), SettingValue::Int(40))]);
    let (h, _) = run("settings set appearance.contrast on");
    assert_eq!(h.calls, vec![SettingsReq::Set("appearance.contrast".into(), SettingValue::Text("on".into()))]);
    let (_, r) = run("settings get neni.klic");
    assert_eq!(r, Err(String::from("NOT_FOUND")));
}

#[test]
fn settings_actions_and_invoke() {
    let (h, r) = run("settings actions | first");
    assert_eq!(r, Ok(()));
    assert_eq!(h.emitted.last().and_then(|v| v.field("target")), Some(Value::str("KINGSTON")));
    let (h, r) = run("settings invoke media.eject KINGSTON");
    assert_eq!(r, Ok(()));
    assert_eq!(h.calls, vec![SettingsReq::Invoke("media.eject".into(), "KINGSTON".into())]);
    let (_, r) = run("settings invoke media.eject");
    assert_eq!(r, Err(String::from("SH_ARGS")));
    let (_, r) = run("settings smaz");
    assert_eq!(r, Err(String::from("SH_ARGS")));
}

#[test]
fn keyboard_layout_alias() {
    let (h, r) = run("keyboard layout");
    assert_eq!(r, Ok(()));
    let v = h.emitted.last().expect("stav");
    assert_eq!(v.field("layout"), Some(Value::str("cz")));
    let Some(Value::List(av)) = v.field("available") else { panic!("{v:?}") };
    assert_eq!(av.len(), 2);
    let (h, _) = run("keyboard layout us");
    assert_eq!(h.calls, vec![SettingsReq::Set("keyboard.layout".into(), SettingValue::Text("us".into()))]);
    let (_, r) = run("keyboard cz");
    assert_eq!(r, Err(String::from("SH_ARGS")));
}
