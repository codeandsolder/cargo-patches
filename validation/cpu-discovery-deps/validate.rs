#[test]
fn detects_host_cpu_and_walks_readable_system_controls() {
    use sysctl::Sysctl;
    let host = archspec::cpu::host().unwrap();
    assert!(!host.name().is_empty());
    assert!(!host.family().name().is_empty());
    #[cfg(target_os = "linux")]
    {
        let ctl = sysctl::Ctl::new("kernel.ostype").unwrap();
        assert_eq!(ctl.value_string().unwrap(), "Linux");
        let kernel = sysctl::Ctl::new("kernel").unwrap();
        assert!(kernel.into_iter().filter_map(Result::ok)
            .any(|ctl| ctl.name().is_ok_and(|name| name == "kernel.ostype")));
    }
}
