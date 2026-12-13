use super::*;

#[test]
fn resolves_system_and_explicit_modes() {
    for (preference, expected) in [
        (Some("ko"), Locale::Ko),
        (Some("ko-KR"), Locale::Ko),
        (Some("en-US"), Locale::En),
        (Some("ja-JP"), Locale::En),
        (None, Locale::En),
    ] {
        assert_eq!(Mode::System.resolve(preference), expected);
        assert_eq!(Mode::En.resolve(preference), Locale::En);
        assert_eq!(Mode::Ko.resolve(preference), Locale::Ko);
    }
}

#[test]
fn settings_survive_reopening_and_handle_corruption() {
    let home = tempfile::tempdir().unwrap();
    let path = settings_path(home.path());
    assert_eq!(read_mode(&path).unwrap(), Mode::System);
    save_mode(&path, Mode::Ko).unwrap();
    assert_eq!(read_mode(&path).unwrap(), Mode::Ko);
    save_mode(&path, Mode::En).unwrap();
    assert_eq!(read_mode(&path).unwrap(), Mode::En);
    for invalid in [b"oops".as_slice(), br#""ja""#] {
        std::fs::write(&path, invalid).unwrap();
        assert_eq!(read_mode(&path).unwrap(), Mode::System);
    }
    save_mode(&path, Mode::System).unwrap();
    assert_eq!(read_mode(&path).unwrap(), Mode::System);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), r#""system""#);
}

#[test]
fn a_failed_save_preserves_previous_data() {
    let home = tempfile::tempdir().unwrap();
    let path = settings_path(home.path());
    std::fs::create_dir_all(&path).unwrap();
    let old_data = path.join("preserve");
    std::fs::write(&old_data, "user data").unwrap();
    assert!(save_mode(&path, Mode::Ko).is_err());
    assert_eq!(std::fs::read_to_string(old_data).unwrap(), "user data");
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn catalog_handles_missing_locale_entries_and_literal_argument_content() {
    assert_eq!(Locale::En.text("language.menu"), "Language");
    assert_eq!(Locale::Ko.text("language.menu"), "언어");
    assert_eq!(Locale::Ko.text("missing"), "메시지를 표시할 수 없습니다.");
    assert_eq!(
        Locale::Ko.format("language.save_failed", &[("detail", "path {detail}")]),
        "언어 설정을 저장하지 못했습니다. 다시 시도하세요.\npath {detail}"
    );
}
