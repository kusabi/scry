use scry_core::Memory;
use scry_core::code_graph::{Kind, code_graph, function_graph};

struct Code(Vec<u8>);

impl Memory for Code {
    fn read(&self, address: u64, out: &mut [u8]) -> bool {
        let at = address as usize - 0x1000;
        self.0.get(at..at + out.len()).map(|b| out.copy_from_slice(b)).is_some()
    }
}

/// A function that splits in two: one way ends at once, the other jumps on to the end.
fn code() -> Code {
    let mut bytes = vec![0xcc; 0x3000];
    let part = |bytes: &mut Vec<u8>, at: usize, part: &[u8]| bytes[at..at + part.len()].copy_from_slice(part);
    part(&mut bytes, 0x0, &[0x85, 0xc0, 0x74, 0x06]); // test eax, eax; jz 100A
    part(&mut bytes, 0x4, &[0x90, 0xeb, 0x0a]); // nop; jmp 1011
    part(&mut bytes, 0xa, &[0xc3]); // ret
    part(&mut bytes, 0x11, &[0x90, 0xc3]); // nop; ret
    Code(bytes)
}

#[test]
fn only_what_leads_to_the_end_is_drawn() {
    let graph = code_graph(&code(), true, 0x1000, 0x1012);
    let starts: Vec<u64> = graph.blocks.iter().map(|b| b.start).collect();
    assert_eq!(starts, [0x1000, 0x1004, 0x1011], "the way that ends at once is left out");
    assert_eq!(graph.end, Some(2));
    let links: Vec<_> = graph.links.iter().map(|l| (l.from, l.to, l.kind)).collect();
    assert_eq!(links, [(0, 1, Kind::Next), (1, 2, Kind::Jump)]);
}

#[test]
fn no_way_is_said() {
    let graph = code_graph(&code(), true, 0x1000, 0x2800);
    assert_eq!(graph.end, None);
    assert!(graph.blocks.is_empty());
    assert!(graph.seen > 0);
}

#[test]
fn a_call_is_a_link_and_goes_on_after_it() {
    let mut code = code();
    // call 1020, which holds the end; then the end that follows the call.
    code.0[0..5].copy_from_slice(&[0xe8, 0x1b, 0x00, 0x00, 0x00]);
    code.0[5] = 0xc3;
    code.0[0x20] = 0xc3;
    let graph = code_graph(&code, true, 0x1000, 0x1020);
    let links: Vec<_> = graph.links.iter().map(|l| l.kind).collect();
    assert_eq!(links, [Kind::Call]);
    assert_eq!(graph.blocks.len(), 2);
}

#[test]
fn the_whole_function_has_every_block_and_no_called_one() {
    let graph = function_graph(&code(), true, 0x1000);
    let starts: Vec<u64> = graph.blocks.iter().map(|b| b.start).collect();
    assert_eq!(starts, [0x1000, 0x1004, 0x100a, 0x1011], "the way that ends at once is there too");
    assert_eq!(graph.end, None);
    let mut code = code();
    code.0[0..5].copy_from_slice(&[0xe8, 0x1b, 0x00, 0x00, 0x00]); // call 1020
    code.0[5] = 0xc3;
    code.0[0x20] = 0xc3;
    assert_eq!(function_graph(&code, true, 0x1000).blocks.len(), 2, "the called function is not followed");
}
