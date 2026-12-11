use sigmaos_id::{render, self_ids, user_name, IdOpts};

#[test]
fn default_output_has_uid_gid_groups() {
    let s = render(&IdOpts::default(), None).unwrap();
    assert!(s.starts_with("uid="));
    assert!(s.contains("gid="));
    assert!(s.contains("groups="));
}

#[test]
fn user_flag_prints_number() {
    let o = IdOpts {
        user: true,
        ..Default::default()
    };
    let s = render(&o, None).unwrap();
    assert!(s.parse::<u32>().is_ok());
}

#[test]
fn name_flag_resolves() {
    let ids = self_ids().unwrap();
    assert!(user_name(ids.euid).is_some());
}

#[test]
fn missing_user_errors() {
    assert!(render(&IdOpts::default(), Some("sigmaos_no_such_user_xyz")).is_err());
}
