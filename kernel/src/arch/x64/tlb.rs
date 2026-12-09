use ftl_utils::spinlock::SpinLock;

use super::get_cpuvar;
use super::smp::cpu_kick;
use super::smp::online_cpus;
use super::vmspace::flush_tlb_local;
use crate::address::UAddr;
use crate::cpuvar::CpuSet;

/// A TLB flush request to other CPUs.
///
/// Only one request is in flight at a time. Each request is identified by the
/// `generation`.
struct TlbFlush {
    cr3: u64,
    uaddr: UAddr,
    len: usize,
    pending_cpus: CpuSet,
    generation: u64,
}

static TLB_FLUSH: SpinLock<TlbFlush> = SpinLock::new(TlbFlush {
    cr3: 0,
    uaddr: UAddr::new(0),
    len: 0,
    pending_cpus: CpuSet::empty(),
    generation: 0,
});

/// TLB shootdown: Asks other CPUs to flush their TLB, and waits for them to
/// complete.
///
/// # Note
///
/// The caller must not hold any spin locks. This CPU waits for the other CPUs.
pub(super) fn flush_tlb_remote(cr3: u64, uaddr: UAddr, len: usize) {
    // Create a list of targets to send IPI to.
    let self_id = get_cpuvar().cpu_id;
    let mut targets = online_cpus();
    targets.remove(self_id);

    if targets.is_empty() {
        // No other CPUs.
        return;
    }

    let generation = loop {
        let mut req = TLB_FLUSH.lock();

        if req.pending_cpus.is_empty() {
            // No ongoing TLB flush request. Post our request.
            let generation = req.generation.wrapping_add(1);
            *req = TlbFlush {
                cr3,
                uaddr,
                len,
                pending_cpus: targets,
                generation,
            };
            break generation;
        }

        drop(req);

        // Another CPU has posted a request. Handle it first.
        handle_tlb_shootdown();
        core::hint::spin_loop();
    };

    // Send IPIs.
    while let Some(cpu_id) = targets.pop() {
        cpu_kick(cpu_id);
    }

    // Wait for the other CPUs to complete the flush.
    loop {
        let req = TLB_FLUSH.lock();
        if req.generation != generation || req.pending_cpus.is_empty() {
            // Our request is done: another CPU has posted a request (new
            // generation), or all other CPUs have flushed.
            break;
        }

        drop(req);
        core::hint::spin_loop();
    }
}

/// Handles a TLB shootdown request from other CPUs.
pub(super) fn handle_tlb_shootdown() {
    let self_id = get_cpuvar().cpu_id;
    let mut req = TLB_FLUSH.lock();

    // Do we need to handle this request?
    if !req.pending_cpus.contains(self_id) {
        return;
    }

    // Flush our TLB, and mark this CPU as done.
    flush_tlb_local(req.cr3, req.uaddr, req.len);
    req.pending_cpus.remove(self_id);
}
