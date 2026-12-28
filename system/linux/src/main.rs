#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(not(test), no_main)]
#![feature(allocator_ext)]

extern crate alloc;

mod arch;
mod container;
mod credentials;
mod endian;
mod fault;
mod fd_table;
mod futex;
mod global;
mod net;
mod open_file;
mod pid_table;
mod process;
mod random;
mod reaper;
mod signal;
mod syscall;
mod thread;
mod types;
mod user;
mod vfs;
mod vm;
mod wait_queue;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::net::SocketAddrV4;
use core::str;

use ftl::allocator;
use ftl::blk::Blk;
use ftl::net::Nic;
use ftl::quota::Quota;
use ftl::vmo::Vmo;
use ftl::vmspace::VmSpace;
use ftl_types::handle::HandleId;
use ftl_types::vmspace::PageAttrs;
use ftl_utils::alignment::align_up;

use crate::container::FrameKind;
use crate::container::StdioConn;
use crate::container::StdioStream;
use crate::global::Global;
use crate::types::errno::Errno;
use crate::vfs::Console;
use crate::vfs::FileLike;

/// The size of the system's heap.
const HEAP_SIZE: usize = 128 * 1024 * 1024;

unsafe extern "C" {
    /// The end of the image, defined by the linker by default.
    static _end: u8;
}

fn parse_cmdline<'a>(
    cmdline: &'a [u8],
    key: &[u8],
) -> Result<Option<&'a [u8]>, ftl_utils::cmdline::Error> {
    for param in ftl_utils::cmdline::Parser::new(cmdline) {
        let param = param?;
        if param.key == key {
            return Ok(Some(param.value));
        }
    }
    Ok(None)
}

fn unescape(value: &[u8]) -> Vec<u8> {
    let mut unescaped = Vec::with_capacity(value.len());
    let mut bytes = value.iter();
    while let Some(&b) = bytes.next() {
        if b != b'\\' {
            unescaped.push(b);
            continue;
        }

        match bytes.next() {
            Some(b'n') => unescaped.push(b'\n'),
            Some(b'\\') => unescaped.push(b'\\'),
            _ => panic!("invalid escape in ftl.arg"),
        }
    }

    unescaped
}

#[unsafe(no_mangle)]
fn main(cmdline: &[u8]) {
    let root_vmspace = unsafe { VmSpace::from_handle(HandleId::new(1)) };
    let root_quota = unsafe { Quota::from_handle(HandleId::new(2)) };
    let image = unsafe { Vmo::from_handle(HandleId::new(3)) };

    // Allocate the VMO for the heap.
    let heap_addr = align_up(&raw const _end as usize, 4096);
    let heap = Vmo::create_zeroed(&root_quota, HEAP_SIZE).expect("failed to create heap VMO");
    root_vmspace
        .map(
            &heap,
            heap_addr,
            0,
            HEAP_SIZE,
            PageAttrs::READ | PageAttrs::WRITE,
        )
        .expect("failed to map heap VMO");

    // SAFETY: The mapped heap is exclusive to the global allocator.
    unsafe { allocator::init(heap_addr as *mut u8, HEAP_SIZE) };

    let init = parse_cmdline(cmdline, b"ftl.run")
        .expect("failed to parse cmdline")
        .expect("ftl.run not found in cmdline");
    let mut args = Vec::new();
    for param in ftl_utils::cmdline::Parser::new(cmdline) {
        let param = param.expect("failed to parse cmdline");
        if param.key == b"ftl.arg" {
            args.push(unescape(param.value));
        }
    }

    let argv: Vec<&[u8]> = init
        .split(|b| b.is_ascii_whitespace())
        .filter(|arg| !arg.is_empty())
        .chain(args.iter().map(Vec::as_slice))
        .collect();
    assert!(!argv.is_empty(), "ftl.run must not be empty");

    let net = parse_cmdline(cmdline, b"ftl.net").expect("failed to parse cmdline");
    let nic_id = parse_cmdline(cmdline, b"ftl.nic").expect("failed to parse cmdline");
    let ports = parse_cmdline(cmdline, b"ftl.ports").expect("failed to parse cmdline");

    let blk_id = parse_cmdline(cmdline, b"ftl.blk").expect("failed to parse cmdline");
    let root_blk = match blk_id {
        Some(blk_id) => {
            let blk_id = str::from_utf8(blk_id).expect("invalid ftl.blk");
            let blk_id = blk_id.parse().expect("invalid ftl.blk");
            Some(unsafe { Blk::from_handle(HandleId::new(blk_id)) })
        }
        None => None,
    };

    let network = match (net, nic_id, ports) {
        (Some(value), _, _) => panic!("unknown ftl.net: {:?}", value),
        (None, Some(nic_id), Some(ports)) => {
            // This is a container system.

            // Parse "ftl.nic".
            let nic_id = str::from_utf8(nic_id).expect("invalid ftl.nic");
            let nic_id = nic_id.parse().expect("invalid ftl.nic");

            // Parse "ftl.ports".
            let ports = str::from_utf8(ports).expect("invalid ftl.ports");
            let (port_min, port_max) = ports.split_once('-').expect("invalid ftl.ports");
            let port_min = port_min.parse().expect("invalid ftl.ports");
            let port_max = port_max.parse().expect("invalid ftl.ports");

            let nic = unsafe { Nic::from_handle(HandleId::new(nic_id)) };
            net::TcpIp::new(nic, None, port_min, port_max)
        }
        (None, Some(nic_id), None) => {
            // Instantiate a NIC for the host system.
            let nic_id = str::from_utf8(nic_id).expect("invalid ftl.nic");
            let nic_id = nic_id.parse().expect("invalid ftl.nic");
            let pnic = unsafe { Nic::from_handle(HandleId::new(nic_id)) };
            let nic = net::create_init_nic(&pnic, net::INIT_PORT_MIN, net::INIT_PORT_MAX)
                .expect("failed to create init NIC");

            net::TcpIp::new(
                nic,
                Some(Arc::new(pnic)),
                net::INIT_PORT_MIN,
                net::INIT_PORT_MAX,
            )
        }
        (None, None, _) => {
            let nic = Nic::create_virtual().expect("failed to create NIC");
            net::TcpIp::new(nic, None, net::INIT_PORT_MIN, net::INIT_PORT_MAX)
        }
    };

    let (stdio_conn, stdio) =
        match parse_cmdline(cmdline, b"ftl.stdio").expect("failed to parse cmdline") {
            Some(addr) => {
                let addr = core::str::from_utf8(addr).expect("invalid ftl.stdio");
                let addr: SocketAddrV4 = addr.parse().expect("invalid ftl.stdio");
                let conn = network
                    .connect_tcp_to(addr)
                    .expect("failed to connect stdio");
                let conn = Arc::new(StdioConn::new(conn));
                let stdout: Arc<dyn FileLike> =
                    Arc::new(StdioStream::new(conn.clone(), FrameKind::Stdout));
                let stderr: Arc<dyn FileLike> =
                    Arc::new(StdioStream::new(conn.clone(), FrameKind::Stderr));
                (Some(conn), Some((stdout, stderr)))
            }
            None => (None, None),
        };

    let console = match parse_cmdline(cmdline, b"ftl.console").expect("failed to parse cmdline") {
        Some(b"none") => None,
        Some(value) => panic!("unknown ftl.console: {:?}", value),
        None => {
            let device = unsafe { ftl::console::Console::from_handle(HandleId::new(4)) };
            Some(Arc::new(
                Console::new(device).expect("failed to create console"),
            ))
        }
    };

    let global = Global::new(
        root_quota,
        root_vmspace,
        image,
        network,
        root_blk,
        console,
        stdio,
        &argv,
    )
    .expect("failed to start the system");

    // Keep the system running until the init process exits.
    let status = loop {
        global.handle_events();
        if let Some(status) = global.init_exit_status() {
            break status;
        }
    };

    // The init process has exited. Report the exit status over the stdio conn.
    let Some(conn) = stdio_conn else {
        panic!("host's init process exited with status {}", status);
    };

    ftl::trace!("init process exited with status {}", status);

    // Send the exit status over the stdio connection.
    while conn.send_exit(status) == Err(Errno::EAGAIN) {
        global.handle_events();
    }

    // Initiate a connection close.
    conn.close();

    // Keep the system running until the host system destroys this thread.
    loop {
        global.handle_events();
    }
}
