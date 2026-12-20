fn diagnose(use_tcx: bool, ebpf: Ebpf) {
    let bpf_fs_writable = use_tcx && {
        let test_pin_path = "/sys/fs/bpf/mermin_test_map";
        let test_result = ebpf
            .maps()
            .next()
            .and_then(|(_, map)| match map.pin(test_pin_path) {
                Ok(_) => match std::fs::remove_file(test_pin_path) {
                    Ok(_) => Some(()),
                    Err(e) => {
                        warn!(
                            event.name = "diagnose.bpf.bpf_fs_cleanup_failed",
                            error = %e,
                            test_path = %test_pin_path,
                            "failed to cleanup test pin, but /sys/fs/bpf is writable"
                        );
                        Some(())
                    }
                },
                Err(e) => {
                    warn!(
                        event.name = "diagnose.bpf.bpf_fs_pin_failed",
                        error = %e,
                        test_path = %test_pin_path,
                        "failed to pin test map to BPF filesystem"
                    );
                    None
                }
            });
        test_result.is_some()
    };
}
