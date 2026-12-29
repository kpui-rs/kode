// @author kongweiguang
#![deny(unsafe_code)]

//! Safe Win32 Job Object ABI layout definitions and constants used by `conpty_win32`.

use core::mem::size_of;

pub(super) const JOB_OBJECT_BASIC_PROCESS_ID_LIST_CLASS: u32 = 3;
pub(super) const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
pub(super) const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
pub(super) const CLOSE_REAP_WAIT_MS: u32 = 2_000;
pub(super) const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
pub(super) const PROCESS_TERMINATE: u32 = 0x0001;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct JobBasicLimitInfo {
    pub(super) per_process_user_time_limit: i64,
    pub(super) per_job_user_time_limit: i64,
    pub(super) limit_flags: u32,
    pub(super) minimum_working_set_size: usize,
    pub(super) maximum_working_set_size: usize,
    pub(super) active_process_limit: u32,
    pub(super) affinity: usize,
    pub(super) priority_class: u32,
    pub(super) scheduling_class: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct IoCounters {
    pub(super) read_operation_count: u64,
    pub(super) write_operation_count: u64,
    pub(super) other_operation_count: u64,
    pub(super) read_transfer_count: u64,
    pub(super) write_transfer_count: u64,
    pub(super) other_transfer_count: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct JobExtendedLimitInfo {
    pub(super) basic_limit_information: JobBasicLimitInfo,
    pub(super) io_info: IoCounters,
    pub(super) process_memory_limit: usize,
    pub(super) job_memory_limit: usize,
    pub(super) peak_process_memory_used: usize,
    pub(super) peak_job_memory_used: usize,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<JobExtendedLimitInfo>() == 144);

#[repr(C)]
#[derive(Default)]
pub(super) struct JobProcessIdList {
    pub(super) number_of_assigned_processes: u32,
    pub(super) number_of_process_ids_in_list: u32,
    pub(super) process_id_list: [usize; 16],
}

#[repr(C)]
pub(super) struct ProcessEntry32W {
    pub(super) dw_size: u32,
    pub(super) cnt_usage: u32,
    pub(super) th32_process_id: u32,
    pub(super) th32_default_heap_id: usize,
    pub(super) th32_module_id: u32,
    pub(super) cnt_threads: u32,
    pub(super) th32_parent_process_id: u32,
    pub(super) pc_pri_class_base: i32,
    pub(super) dw_flags: u32,
    pub(super) sz_exe_file: [u16; 260],
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ProcessEntry32W>() == 568);

impl Default for ProcessEntry32W {
    fn default() -> Self {
        Self {
            dw_size: size_of::<Self>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        }
    }
}

/// Computes the transitive child PIDs rooted at `root_pid` from `(pid, parent_pid)` pairs.
pub(super) fn descendant_pids(pairs: &[(u32, u32)], root_pid: u32) -> Vec<u32> {
    let mut found = Vec::new();
    let mut stack = vec![root_pid];
    while let Some(parent) = stack.pop() {
        for &(pid, ppid) in pairs {
            if ppid == parent && pid != 0 && pid != root_pid && !found.contains(&pid) {
                found.push(pid);
                stack.push(pid);
            }
        }
    }
    found
}
