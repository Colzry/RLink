use rlink::{
    i18n::{self, Language},
    model::{Kind, Profile},
};

// Run in a separate integration-test process so changing the UI locale
// cannot affect any concurrently running mount tests.
#[test]
fn change_language_and_reload_without_rewriting_connections() -> anyhow::Result<()> {
    #[cfg(unix)]
    keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
    let dir = tempfile::tempdir()?;
    let mut p = Profile::new(Kind::Dav, &[]);
    p.name = "相册 & Photos".into();
    p.host = "https://example.org/dav/".into();
    rlink::model::save(dir.path(), std::slice::from_ref(&p))?;
    let settings = dir.path().join("profiles.dat");
    let before = std::fs::read(&settings)?;
    Language::init(dir.path());
    assert_eq!(Language::current(), Language::system());
    let url = p.address();
    Language::Chinese.select(dir.path())?;
    assert_eq!(i18n::mount(), "挂载");
    assert_eq!(i18n::saved_name(&p.name), "已保存「相册 & Photos」");
    assert_eq!(p.address(), url);
    assert_eq!(Kind::Share.label(), "本地分享");
    assert_eq!(p.clone().dav_fields()?.0, url);
    Language::init(&dir.path().join("empty"));
    assert_eq!(Language::current(), Language::system());
    Language::init(dir.path());
    assert_eq!(i18n::settings(), "设置");
    assert!(Language::English.select(&settings).is_err());
    assert_eq!(i18n::settings(), "设置");
    Language::English.select(dir.path())?;
    Language::init(dir.path());
    assert_eq!(i18n::settings(), "Settings");
    assert_eq!(i18n::saved_name(&p.name), "Saved “相册 & Photos”");
    assert_eq!(std::fs::read(&settings)?, before);
    p.name.clear();
    assert_eq!(
        p.validate().unwrap_err().to_string(),
        "Enter a connection name."
    );
    Ok(())
}
