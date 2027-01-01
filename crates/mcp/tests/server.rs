//! A real client's requests over HTTP, on this very process as the game.

use scry_core::value::{Number, Style, ValueType};
use scry_mcp::{Server, serve};
use scry_session::{Action, AiLevel, Session};
use scry_table::Place;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, MutexGuard};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

struct Desk {
    session: Arc<Mutex<Session>>,
    port: u16,
}

/// The status, and all that was answered.
fn send(port: u16, head: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let len = body.len();
    let accept = "Accept: application/json, text/event-stream\r\nContent-Type: application/json";
    write!(stream, "{head}\r\n{accept}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}").unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    (status, text.split_once("\r\n\r\n").unwrap().1.into())
}

fn request(method: &str, params: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
}

impl Desk {
    fn new(level: AiLevel) -> Desk {
        let session = Session::start();
        let server = serve(&session, 0, TOKEN).unwrap();
        let port = server.port;
        {
            let mut s = session.lock().unwrap();
            s.apply(Action::Attach(std::process::id())).unwrap();
            s.ai.level = level;
            s.ai.open(Box::new(server));
        }
        Desk { session, port }
    }

    fn s(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap()
    }

    fn ask(&self, method: &str, params: Value) -> Value {
        let head = format!("POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}", self.port);
        let (status, body) = send(self.port, &head, &request(method, params));
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()["result"].clone()
    }

    fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        let result = self.ask("tools/call", json!({ "name": tool, "arguments": args }));
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        if result["isError"] == true { Err(text) } else { Ok(serde_json::from_str(&text).unwrap()) }
    }

    fn look(self) -> Desk {
        self.call("status", json!({})).unwrap();
        self
    }
}

fn at<T>(value: &T) -> String {
    format!("{:X}", &raw const *value as usize)
}

#[test]
fn only_who_has_the_token_gets_in_and_no_web_page() {
    let desk = Desk::new(AiLevel::Game);
    let body = request("tools/call", json!({ "name": "status", "arguments": {} }));
    let port = desk.port;
    let host = format!("Host: 127.0.0.1:{port}");
    let token = format!("Authorization: Bearer {TOKEN}");
    let post = "POST /mcp HTTP/1.1";
    let wrong = "Authorization: Bearer 0123456789abcdef0123456789abcdeX";
    assert_eq!(send(port, &format!("{post}\r\n{host}"), &body).0, 401);
    assert_eq!(send(port, &format!("{post}\r\n{host}\r\n{wrong}"), &body).0, 401);
    assert_eq!(send(port, &format!("{post}\r\n{host}\r\nAuthorization: Bearer "), &body).0, 401);
    // Even with the token: a page's own name that leads here, and a page that sends requests here.
    assert_eq!(send(port, &format!("{post}\r\nHost: evil.example\r\n{token}"), &body).0, 403);
    assert_eq!(send(port, &format!("{post}\r\n{host}\r\n{token}\r\nOrigin: https://evil.example"), &body).0, 403);
    assert_eq!(send(port, &format!("{post}\r\n{host}\r\n{token}\r\nOrigin: http://127.0.0.1"), &body).0, 403);
    assert_eq!(send(port, &format!("{post}\r\n{host}\r\n{token}"), &body).0, 200);
    assert_eq!(desk.s().ai.deeds.len(), 1, "only the last one got to the session");
    assert!(serve(&desk.session, 0, "short").is_err());
}

#[test]
fn it_says_who_it_is_and_what_it_can_do() {
    let desk = Desk::new(AiLevel::Look);
    let hello = json!({
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" },
    });
    let info = desk.ask("initialize", hello);
    assert_eq!(info["serverInfo"]["name"], "scry");
    assert!(info["instructions"].as_str().unwrap().contains("status"));
    let tools = desk.ask("tools/list", json!({}));
    let tools = tools["tools"].as_array().unwrap();
    assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object" && t["description"].is_string()));
    let read_only =
        |name: &str| tools.iter().find(|t| t["name"] == name).unwrap()["annotations"]["readOnlyHint"].clone();
    assert_eq!((read_only("read_memory"), read_only("write_memory")), (json!(true), json!(false)));
}

#[test]
fn each_level_allows_what_it_says_and_no_more() {
    let value = Box::new(4711i32);
    let edit = json!({ "name": "Health", "address": at(&*value), "type": "4 Bytes" });
    let write = json!({ "address": at(&*value), "type": "4 Bytes", "value": "5" });
    let read = json!({ "address": at(&*value), "type": "4 Bytes" });
    for level in AiLevel::ALL {
        let desk = Desk::new(level).look();
        assert_eq!(desk.call("read_memory", read.clone()).unwrap()[0]["value"], "4711");
        let edited = desk.call("add_entry", edit.clone());
        assert_eq!(edited.is_ok(), level >= AiLevel::Table, "{edited:?}");
        assert_eq!(desk.s().table.all_entries().len(), usize::from(level >= AiLevel::Table));
        if level < AiLevel::Game {
            // Every tool that needs more, also when it is called wrongly.
            let tools = desk.ask("tools/list", json!({}));
            for tool in tools["tools"].as_array().unwrap() {
                let about = tool["description"].as_str().unwrap();
                let is_more = about.contains("Needs the level \"Change the game\"")
                    || level < AiLevel::Table && about.contains("Needs the level \"Edit the table\"");
                if is_more {
                    let why = desk.call(tool["name"].as_str().unwrap(), json!({})).unwrap_err();
                    assert!(why.contains("Only the user can change"), "{}: {why}", tool["name"]);
                }
            }
            assert!(desk.call("write_memory", write.clone()).unwrap_err().contains("refused"));
            assert_eq!(unsafe { (&raw const *value).read_volatile() }, 4711);
        } else {
            assert_eq!(desk.call("write_memory", write.clone()).unwrap(), json!({ "before": "4711", "now": "5" }));
            assert_eq!(unsafe { (&raw const *value).read_volatile() }, 5);
        }
    }
}

#[test]
fn the_session_itself_refuses_too() {
    let mut s = Session::default();
    s.apply(Action::Attach(std::process::id())).unwrap();
    let mut value = Box::new(1i32);
    let address = &raw mut *value as u64;
    let write = || Action::WriteMemory { address, bytes: vec![2, 0, 0, 0] };
    s.ai.level = AiLevel::Game;
    assert!(s.apply_for_ai(write()).is_err(), "access is off");
    s.ai.open(Box::new(()));
    // Only for the user, whatever the level, also in one with what is allowed.
    let group = || Action::AddGroup { description: "G".into(), place: Place::Inside(None) };
    let path = std::path::PathBuf::from("x.CT");
    for action in [
        Action::Attach(std::process::id()),
        Action::Detach,
        Action::NewTable,
        Action::OpenTable(path.clone()),
        Action::SaveTable { path, overwrite: true },
        Action::AnswerLua { id: 1, yes: true },
        Action::RunConsole("writeInteger(1, 1)".into()),
        Action::AcceptCollector,
        Action::AttachCollector,
        Action::SetTableText { part: scry_table::TableText::LuaScript, text: "x".into() },
        Action::Together(vec![group(), Action::Detach]),
        Action::Together(vec![group(), write()]),
    ] {
        let name = format!("{action:?}");
        assert!(s.apply_for_ai(action).unwrap_err().contains("only the user"), "{name}");
    }
    assert!(s.table.all_entries().is_empty() && s.game().is_some());
    for (level, is_allowed) in [(AiLevel::Look, false), (AiLevel::Table, false), (AiLevel::Game, true)] {
        s.ai.level = level;
        assert_eq!(s.apply_for_ai(write()).is_ok(), is_allowed);
    }
    s.ai.level = AiLevel::Table;
    s.apply_for_ai(Action::Together(vec![group(), group()])).unwrap();
    s.ai.close();
    assert!(s.apply_for_ai(group()).is_err());
    std::hint::black_box(&mut value);
}

#[test]
fn it_ends_at_once_when_the_user_turns_it_off() {
    let desk = Desk::new(AiLevel::Game).look();
    desk.s().ai.close();
    for _ in 0..200 {
        if TcpStream::connect(("127.0.0.1", desk.port)).is_err() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("still listening");
}

#[test]
fn ids_from_another_table_are_not_used() {
    let desk = Desk::new(AiLevel::Table);
    assert!(desk.call("list_entries", json!({})).unwrap_err().contains("status"), "it has not looked yet");
    let desk = desk.look();
    let id = desk.call("add_group", json!({ "name": "Mine" })).unwrap()["id"].clone();
    {
        let mut s = desk.s();
        s.apply(Action::NewTable).unwrap();
        s.apply(Action::AddGroup { description: "The user's".into(), place: Place::Inside(None) }).unwrap();
    }
    assert!(desk.call("delete_entries", json!({ "ids": [id] })).unwrap_err().contains("another table"));
    let desk = desk.look();
    assert!(desk.call("get_entry", json!({ "id": 4_000_000 })).unwrap_err().contains("no entry"));
    assert_eq!(desk.s().table.all_entries().len(), 1);
}

#[test]
fn each_change_is_one_step_and_only_its_own_are_undone() {
    let desk = Desk::new(AiLevel::Table).look();
    let entry = json!({ "name": "Gold", "address": "[[10000+10]+8]+4", "type": "String", "length": 20 });
    let added = desk.call("add_entry", entry).unwrap();
    assert_eq!(added["address"], "[[10000+10]+8]+4");
    {
        let s = desk.s();
        let change = s.entry_change(s.table.all_entries()[0]);
        assert_eq!((change.offsets, change.length), (vec!["8".to_string(), "4".into()], 20));
    }
    desk.s().table.undo();
    assert!(desk.s().table.all_entries().is_empty(), "one step");
    desk.s().table.redo();
    desk.call("undo", json!({})).unwrap();
    assert!(desk.s().table.all_entries().is_empty());
    desk.s().apply(Action::AddGroup { description: "The user's".into(), place: Place::Inside(None) }).unwrap();
    assert!(desk.call("undo", json!({})).unwrap_err().contains("not yours"));
    assert_eq!(desk.s().table.all_entries().len(), 1);
}

#[test]
fn what_is_on_can_always_be_turned_off() {
    let value = Box::new(100i32);
    let desk = Desk::new(AiLevel::Game).look();
    let group = desk.call("add_group", json!({ "name": "G" })).unwrap()["id"].clone();
    let entry = json!({ "name": "V", "address": at(&*value), "type": "4 Bytes", "inside": group });
    let id = desk.call("add_entry", entry).unwrap()["id"].clone();
    desk.call("set_active", json!({ "id": id, "on": true })).unwrap();
    // Not even by way of what it is in, and at no level is a held value moved or let go by an edit.
    for level in [AiLevel::Table, AiLevel::Game] {
        desk.s().ai.level = level;
        assert!(desk.call("delete_entries", json!({ "ids": [group] })).unwrap_err().contains("turn it off first"));
        assert!(desk.call("undo", json!({})).unwrap_err().contains("held"));
        let moved = desk.call("edit_entry", json!({ "id": id, "address": "10000" }));
        assert!(moved.unwrap_err().contains("held"));
        assert!(!desk.s().table.can_redo(), "nothing stays behind of what was refused");
    }
    let node = desk.s().table.all_entries()[1];
    assert!(desk.s().is_active(node));
    desk.call("edit_entry", json!({ "id": id, "name": "Health" })).unwrap();
    assert!(desk.s().is_active(node), "a name changes nothing in the game");
    desk.call("set_active", json!({ "id": id, "on": false })).unwrap();
    desk.call("delete_entries", json!({ "ids": [group] })).unwrap();

    let empty = json!({ "name": "S", "script": "[ENABLE]\nalloc(mem,64)\n[DISABLE]\n" });
    let id = desk.call("add_script", empty).unwrap()["id"].clone();
    assert!(desk.call("set_active", json!({ "id": id, "on": true })).unwrap_err().contains("[DISABLE]"));
    let whole = "[ENABLE]\nalloc(mem,64)\n[DISABLE]\ndealloc(mem)\n";
    desk.call("edit_entry", json!({ "id": id, "script": whole })).unwrap();
    assert_eq!(desk.call("check_script", json!({ "script": whole })).unwrap()["ok"], true);
    desk.call("set_active", json!({ "id": id, "on": true })).unwrap();
    assert!(desk.call("delete_entries", json!({ "ids": [id] })).unwrap_err().contains("is on"));
    desk.call("set_active", json!({ "id": id, "on": false })).unwrap();
}

#[test]
fn code_is_not_written_without_a_script() {
    let desk = Desk::new(AiLevel::Game).look();
    let code = format!("{:X}", at::<i32> as *const () as usize);
    let write = json!({ "address": code, "type": "Array of byte", "value": "90 90" });
    assert!(desk.call("write_memory", write).unwrap_err().contains("script"));
    let entry = json!({ "name": "C", "address": code, "type": "Array of byte", "length": 2 });
    let id = desk.call("add_entry", entry).unwrap()["id"].clone();
    assert!(desk.call("set_value", json!({ "id": id, "value": "90 90" })).unwrap_err().contains("script"));
}

#[test]
fn lua_that_writes_asks_nobody_and_stays_off() {
    let mut value = Box::new(7i32);
    let desk = Desk::new(AiLevel::Game).look();
    let address = format!("0x{:X}", &raw mut *value as usize);
    let script =
        format!("[ENABLE]\n{{$lua}}\nwriteInteger({address}, 8)\n[DISABLE]\n{{$lua}}\nwriteInteger({address}, 7)\n");
    let id = desk.call("add_script", json!({ "name": "L", "script": script })).unwrap()["id"].clone();
    let why = desk.call("set_active", json!({ "id": id, "on": true })).unwrap_err();
    assert!(why.contains("Only they can turn it on"), "{why}");
    let mut s = desk.s();
    assert!(s.question().is_none());
    assert!(!s.messages.iter().any(|m| m.is_error && m.is_asked), "no window opens while the user plays");
    assert_eq!(unsafe { (&raw const *value).read_volatile() }, 7);
    // The user is asked as ever.
    let entry = s.table.all_entries()[0];
    s.apply(Action::Freeze { entry, on: true }).unwrap();
    drop(s);
    for _ in 0..500 {
        if desk.s().question().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the user was not asked");
}

#[test]
fn it_scans_but_not_over_the_users_own() {
    let rare = 0x5eed_1234_i32 ^ std::process::id() as i32;
    let mut value = Box::new(rare);
    let desk = Desk::new(AiLevel::Look).look();
    let scan = json!({ "type": "4 Bytes", "compare": "exact", "value": rare.to_string() });
    let found = desk.call("scan_first", scan.clone()).unwrap();
    assert!(found["found"].as_u64().unwrap() >= 1, "{found}");
    unsafe { (&raw mut *value).write_volatile(rare - 1) };
    let next = desk.call("scan_next", json!({ "compare": "decreased_by", "value": "1" })).unwrap();
    let here = at(&*value);
    assert!(next["results"].as_array().unwrap().iter().any(|r| r["address"] == here.as_str()), "{next}");
    desk.call("scan_undo", json!({})).unwrap();
    {
        let mut s = desk.s();
        let kind = scry_core::scan::Kind::Number { kind: Number::Int, big_endian: false };
        let options = scry_core::scan::Options { kind, ..Default::default() };
        s.apply(Action::NewScan).unwrap();
        s.apply(Action::FirstScan(options, scry_core::scan::Test::Exact("4242".into()))).unwrap();
    }
    assert!(desk.call("scan_first", scan).unwrap_err().contains("user's own"));
    assert!(desk.call("scan_next", json!({ "compare": "changed" })).unwrap_err().contains("user's own"));
}

/// Not a test: a game for the next one. Says where its value is, and changes it all the time.
#[test]
#[ignore]
fn game() {
    let mut value = Box::new(0i32);
    println!("at {:X} here", &raw mut *value as usize);
    for _ in 0..6000 {
        unsafe { (&raw mut *value).write_volatile((&raw const *value).read_volatile() + 1) };
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn it_watches_and_stops_a_game() {
    use std::io::BufRead;
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    let command = command.args(["game", "--exact", "--ignored", "--nocapture"]).stdout(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
    let address = lines.find_map(|l| Some(l.split_once("at ")?.1.strip_suffix(" here")?.to_string())).unwrap();
    let desk = Desk::new(AiLevel::Look);
    desk.s().apply(Action::Attach(child.id())).unwrap();
    let desk = desk.look();
    let watch = json!({ "address": address, "size": 4, "finds": "writes", "name": "Count" });
    let watch = desk.call("watch_value", watch).unwrap()["watch"].clone();
    let mut found = Value::Null;
    for _ in 0..200 {
        found = desk.call("watch_results", json!({ "watch": watch })).unwrap();
        if found["found"].as_u64() > Some(0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(found["code"][0]["writes"], true, "{found}");
    assert!(desk.call("pause", json!({})).unwrap_err().contains("refused"));
    desk.call("stop_watch", json!({ "watch": watch })).unwrap();

    desk.s().ai.level = AiLevel::Game;
    // What the user made is not the AI's to take away.
    let theirs = {
        let mut s = desk.s();
        let address = s.eval(&address).unwrap() + 64;
        s.apply(Action::AddBreakpoint {
            address,
            size: 4,
            access: scry_core::watch::Access::Writes,
            condition: String::new(),
        })
        .unwrap();
        s.breakpoints.all[0].id
    };
    assert!(desk.call("remove_breakpoint", json!({ "breakpoint": theirs })).unwrap_err().contains("only the user"));
    let mine = json!({ "address": address, "at": "writes", "size": 4 });
    let mine = desk.call("add_breakpoint", mine).unwrap()["breakpoint"].clone();
    let is_stopped = |desk: &Desk| desk.call("status", json!({})).unwrap()["game_flow"]["stopped_before"].is_string();
    for _ in 0..200 {
        if is_stopped(&desk) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(is_stopped(&desk));
    assert!(desk.call("step", json!({ "kind": "over" })).unwrap()["registers"].is_object());
    desk.call("remove_breakpoint", json!({ "breakpoint": mine })).unwrap();
    desk.call("resume", json!({})).unwrap();
    desk.s().apply(Action::LetGo).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn reads_code_entries_and_types() {
    let desk = Desk::new(AiLevel::Table).look();
    let code = format!("{:X}", at::<i32> as *const () as usize);
    let lines = desk.call("disassemble", json!({ "address": code, "lines": 3 })).unwrap();
    assert_eq!(lines.as_array().unwrap().len(), 3);
    desk.call("set_comment", json!({ "address": code, "header": "int at(int* value)" })).unwrap();
    let comments = desk.call("list_comments", json!({ "search": "INT AT" })).unwrap();
    assert_eq!(comments["found"], 1);
    let field = json!({ "structure": "Player", "offset": 16, "name": "Health", "type": "Float" });
    desk.call("set_field", field).unwrap();
    assert_eq!(desk.call("get_structure", json!({ "name": "Player" })).unwrap()[0]["name"], "Health");
    assert!(desk.call("no_such_tool", json!({})).is_err());
    assert!(desk.call("list_entries", json!({ "serach": "x" })).unwrap_err().contains("serach"));
    let shown = ValueType::number(Number::Int).format(&[1, 0, 0, 0], Style::default());
    assert_eq!(shown, "1");
}

#[test]
fn a_dropped_server_is_gone() {
    let session = Session::start();
    let Server { port, .. } = serve(&session, 0, TOKEN).unwrap();
    let start = std::time::Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "it still answers");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
