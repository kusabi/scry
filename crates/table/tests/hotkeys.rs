use scry_table::{Hotkey, Table};

const TABLE: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<CheatTable>\r\n  <CheatEntries>\r\n    <CheatEntry>\r\n      <ID>4</ID>\r\n      <Description>\"HP\"</Description>\r\n      <Hotkeys>\r\n        <Hotkey>\r\n          <Action>Set Value</Action>\r\n          <Keys>\r\n            <Key>17</Key>\r\n            <Key>121</Key>\r\n          </Keys>\r\n          <Value>20</Value>\r\n          <ID>0</ID>\r\n        </Hotkey>\r\n        <Hotkey>\r\n          <Action>Toggle Activation Allow Increase</Action>\r\n          <Keys/>\r\n          <ID>3</ID>\r\n          <ActivateSound TTS=\"EN\">Activated</ActivateSound>\r\n        </Hotkey>\r\n      </Hotkeys>\r\n    </CheatEntry>\r\n  </CheatEntries>\r\n</CheatTable>\r\n";

#[test]
fn an_edit_writes_only_what_differs() {
    let mut table = Table::parse(TABLE).unwrap();
    let entry = table.entries(None)[0];
    let mut all = table.hotkeys(entry);
    assert_eq!((all[0].action.as_str(), all[0].value.as_str(), &all[0].keys[..]), ("Set Value", "20", &[17, 121][..]));
    assert_eq!((all[1].on_sound.as_deref(), all[1].keys.len()), (Some("Activated"), 0));
    table.edit(|e| e.set_hotkeys(entry, &all));
    assert_eq!(table.to_xml(), TABLE);

    all[0].value = "25".into();
    table.edit(|e| e.set_hotkeys(entry, &all));
    assert_eq!(table.to_xml(), TABLE.replace("<Value>20", "<Value>25"));
    all[0].value = "20".into();
    all[0].keys = vec![18, 65];
    table.edit(|e| e.set_hotkeys(entry, &all));
    assert_eq!(table.to_xml(), TABLE.replace("<Key>17", "<Key>18").replace("<Key>121", "<Key>65"));
    assert_eq!(table.hotkeys(entry), all);
}

#[test]
fn hotkeys_come_and_go() {
    let mut table = Table::parse(TABLE).unwrap();
    let entry = table.entries(None)[0];
    let mut all = table.hotkeys(entry);
    all.remove(0);
    let new = Hotkey { action: "Set Value".into(), keys: vec![113], value: "7".into(), ..Default::default() };
    all.push(new);
    table.edit(|e| e.set_hotkeys(entry, &all));
    let text = table.to_xml();
    let made = "        <Hotkey>\r\n          <Action>Set Value</Action>\r\n          <Keys>\r\n            <Key>113</Key>\r\n          </Keys>\r\n          <Value>7</Value>\r\n          <ID>4</ID>\r\n        </Hotkey>\r\n";
    assert!(text.contains(made), "{text}");
    assert!(text.contains("<ActivateSound TTS=\"EN\">Activated</ActivateSound>") && !text.contains("<Key>121"));
    table.edit(|e| e.set_hotkeys(entry, &[]));
    assert!(!table.to_xml().contains("Hotkey"));
}
