use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
};

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::cache::MailCache;

const KEYRING_SERVICE: &str = "io.github.postbird.Mail";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Account {
    pub email: String,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sender_name: String,
    pub kind: AccountKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goa_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub alias_names: BTreeMap<String, String>,
}

impl Account {
    pub fn sender_name_for(&self, address: &str) -> &str {
        self.alias_names
            .get(&address.to_ascii_lowercase())
            .map_or(&self.sender_name, String::as_str)
    }

    pub fn sender_address(&self, requested: Option<&str>) -> Result<String> {
        let requested = requested.unwrap_or(&self.email).trim();
        std::iter::once(&self.email).chain(&self.aliases)
            .find(|address| address.eq_ignore_ascii_case(requested))
            .cloned()
            .context("The From address is not configured for this account. Choose another address or add it in Settings → Accounts → Aliases.")
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    GmailAppPassword,
    GnomeOnlineAccounts,
}

#[derive(Clone)]
pub struct AccountStore {
    config_dir: PathBuf,
}

impl AccountStore {
    pub fn open() -> Result<Self> {
        let dirs = ProjectDirs::from("io.github", "Postbird", "Postbird")
            .context("could not determine the user configuration directory")?;
        let store = Self {
            config_dir: dirs.config_dir().to_path_buf(),
        };
        fs::create_dir_all(&store.config_dir)?;
        Ok(store)
    }

    #[cfg(test)]
    pub(crate) fn at(config_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&config_dir)?;
        Ok(Self { config_dir })
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let path = self.config_dir.join("accounts.json");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let stored: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("could not parse {}", path.display()))?;
        stored
            .into_iter()
            .filter(|account| {
                !matches!(
                    account.get("kind").and_then(serde_json::Value::as_str),
                    None | Some("google_oauth")
                )
            })
            .map(serde_json::from_value)
            .collect::<serde_json::Result<Vec<_>>>()
            .with_context(|| format!("could not parse {}", path.display()))
    }

    pub fn save_app_password_account(&self, mut account: Account, password: &str) -> Result<()> {
        if self
            .accounts()?
            .iter()
            .any(|existing| existing.email == account.email && existing.kind != account.kind)
        {
            bail!("Remove the existing account before changing its sign-in method");
        }
        if let Ok(existing) = self.account(&account.email) {
            account.aliases = existing.aliases;
            account.alias_names = existing.alias_names;
            account.sender_name = existing.sender_name;
        }
        keyring::Entry::new(KEYRING_SERVICE, &account.email)?.set_password(password)?;
        self.upsert_account(&account)
    }

    pub fn save_goa_account(&self, mut account: Account) -> Result<()> {
        if account.kind != AccountKind::GnomeOnlineAccounts || account.goa_id.is_none() {
            bail!("A GOA account ID is required");
        }
        if self
            .accounts()?
            .iter()
            .any(|existing| existing.email == account.email && existing.kind != account.kind)
        {
            bail!("Remove the existing account before changing its sign-in method");
        }
        if let Ok(existing) = self.account(&account.email) {
            account.aliases = existing.aliases;
            account.alias_names = existing.alias_names;
            account.sender_name = existing.sender_name;
        }
        self.upsert_account(&account)
    }

    fn upsert_account(&self, account: &Account) -> Result<()> {
        let mut accounts = self.accounts()?;
        if let Some(existing) = accounts.iter_mut().find(|item| item.email == account.email) {
            *existing = account.clone();
        } else {
            accounts.push(account.clone());
            accounts.sort_by_key(|item| item.email.to_lowercase());
        }
        self.write_json("accounts.json", &accounts)
    }

    pub fn set_sender_name(&self, email: &str, name: &str) -> Result<Account> {
        let mut account = self.account(email)?;
        account.sender_name = validated_name(name)?.to_owned();
        self.upsert_account(&account)?;
        Ok(account)
    }

    pub fn set_aliases<'a>(
        &self,
        email: &str,
        aliases: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Account> {
        let mut account = self.account(email)?;
        let mut normalized: Vec<String> = Vec::new();
        let mut names = BTreeMap::new();
        for (alias, name) in aliases {
            let name = validated_name(name)?;
            let alias = alias.trim();
            if alias.is_empty() {
                if name.is_empty() {
                    continue;
                }
                bail!("Enter an email address for {name}");
            }
            let address = alias
                .parse::<lettre::Address>()
                .with_context(|| format!("Enter a valid email address: {alias}"))?
                .to_string();
            if address.eq_ignore_ascii_case(email) {
                if !name.is_empty() {
                    bail!("Set the primary address’s name in Accounts → From name");
                }
                continue;
            }
            let key = address.to_ascii_lowercase();
            if !name.is_empty()
                && names
                    .insert(key, name.to_owned())
                    .is_some_and(|previous| previous != name)
            {
                bail!("Two different From names were entered for {address}");
            }
            if !normalized
                .iter()
                .any(|item| item.eq_ignore_ascii_case(&address))
            {
                normalized.push(address);
            }
        }
        account.aliases = normalized;
        account.alias_names = names;
        self.upsert_account(&account)?;
        Ok(account)
    }

    pub fn remove_account(&self, email: &str) -> Result<()> {
        let mut accounts = self.accounts()?;
        let kind = accounts
            .iter()
            .find(|account| account.email == email)
            .map(|account| account.kind);
        accounts.retain(|account| account.email != email);
        MailCache::open()?.remove_account(email)?;
        if kind == Some(AccountKind::GmailAppPassword) {
            let entry = keyring::Entry::new(KEYRING_SERVICE, email)?;
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(error) => return Err(error.into()),
            };
        }
        self.write_json("accounts.json", &accounts)
    }

    pub fn app_password(&self, email: &str) -> Result<String> {
        keyring::Entry::new(KEYRING_SERVICE, email)?
            .get_password()
            .context("could not load this account's app password")
    }

    pub fn account(&self, email: &str) -> Result<Account> {
        self.accounts()?
            .into_iter()
            .find(|account| account.email == email)
            .with_context(|| format!("account {email} is not in Postbird"))
    }

    fn write_json<T: Serialize + ?Sized>(&self, filename: &str, value: &T) -> Result<()> {
        let destination = self.config_dir.join(filename);
        let temporary = self.config_dir.join(format!(".{filename}.tmp"));
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(&serde_json::to_vec_pretty(value)?)?;
        fs::rename(temporary, destination)?;
        Ok(())
    }
}

fn validated_name(name: &str) -> Result<&str> {
    if name.chars().any(char::is_control) {
        bail!("The From name cannot contain line breaks or control characters");
    }
    Ok(name.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_metadata_round_trips() {
        let directory = std::env::temp_dir().join(format!("postbird-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let store = AccountStore::at(directory.clone()).unwrap();
        store
            .write_json(
                "accounts.json",
                &[Account {
                    aliases: Vec::new(),
                    alias_names: Default::default(),
                    sender_name: String::new(),
                    email: "person@example.com".into(),
                    display_name: "Person".into(),
                    kind: AccountKind::GmailAppPassword,
                    goa_id: None,
                }],
            )
            .unwrap();
        assert_eq!(store.accounts().unwrap()[0].email, "person@example.com");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn old_oauth_accounts_do_not_block_supported_accounts() {
        let directory = std::env::temp_dir().join(format!(
            "postbird-legacy-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = AccountStore::at(directory.clone()).unwrap();
        store
            .write_json(
                "accounts.json",
                &serde_json::json!([
                    {"email":"old@example.com","display_name":"Old"},
                    {"email":"oauth@example.com","display_name":"OAuth","kind":"google_oauth"},
                    {"email":"goa@example.com","display_name":"GOA","kind":"gnome_online_accounts","goa_id":"goa-1"},
                    {"email":"app@example.com","display_name":"App","kind":"gmail_app_password"}
                ]),
            )
            .unwrap();
        let accounts = store.accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(accounts.iter().all(|account| account.aliases.is_empty()));
        assert!(
            accounts
                .iter()
                .all(|account| account.sender_name.is_empty())
        );
        assert!(
            accounts
                .iter()
                .any(|account| account.kind == AccountKind::GnomeOnlineAccounts)
        );
        assert!(
            accounts
                .iter()
                .any(|account| account.kind == AccountKind::GmailAppPassword)
        );
        assert!(
            std::fs::read_to_string(directory.join("accounts.json"))
                .unwrap()
                .contains("oauth@example.com")
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn aliases_persist_validate_and_survive_reconnection() {
        let directory =
            std::env::temp_dir().join(format!("postbird-alias-test-{}", std::process::id()));
        let store = AccountStore::at(directory.clone()).unwrap();
        let account = Account {
            email: "kent@otron.net".into(),
            display_name: "Kent".into(),
            kind: AccountKind::GnomeOnlineAccounts,
            goa_id: Some("goa-1".into()),
            aliases: Vec::new(),
            alias_names: Default::default(),
            sender_name: String::new(),
        };
        store.save_goa_account(account.clone()).unwrap();
        let other = Account {
            email: "other@example.com".into(),
            ..account.clone()
        };
        store.save_goa_account(other).unwrap();
        let saved = store
            .set_aliases(
                &account.email,
                [
                    (" kent@otron.com ", "  Support Team  "),
                    ("KENT@OTRON.COM", ""),
                    ("KENT@OTRON.NET", ""),
                ],
            )
            .unwrap();
        assert_eq!(saved.aliases, ["kent@otron.com"]);
        let reopened = AccountStore::at(directory.clone()).unwrap();
        let saved_account = reopened.account(&account.email).unwrap();
        assert_eq!(saved_account.aliases, saved.aliases);
        assert_eq!(saved_account.sender_name_for("KENT@OTRON.COM"), "Support Team");
        assert_eq!(
            saved_account.sender_address(None).unwrap(),
            "kent@otron.net"
        );
        assert_eq!(
            saved_account
                .sender_address(Some("KENT@OTRON.COM"))
                .unwrap(),
            "kent@otron.com"
        );
        assert!(
            reopened
                .account("other@example.com")
                .unwrap()
                .sender_address(Some("kent@otron.com"))
                .is_err()
        );
        for invalid in [
            "not-an-email",
            "Kent <kent@otron.com>",
            "a@example.com, b@example.com",
            "a@example.com\r\nBcc: b@example.com",
        ] {
            assert!(
                store
                    .set_aliases(&account.email, [("new@example.com", ""), (invalid, "")])
                    .is_err()
            );
            assert_eq!(
                store.account(&account.email).unwrap().aliases,
                saved.aliases
            );
        }
        store.save_goa_account(account.clone()).unwrap();
        assert_eq!(
            store.account(&account.email).unwrap().alias_names,
            saved.alias_names
        );
        for invalid in [
            vec![("kent@otron.com", "Line\nBreak")],
            vec![("kent@otron.com", "One"), ("KENT@OTRON.COM", "Two")],
            vec![("", "Missing Address")],
        ] {
            assert!(store.set_aliases(&account.email, invalid).is_err());
            assert_eq!(
                store.account(&account.email).unwrap().alias_names,
                saved.alias_names
            );
        }
        assert!(
            store
                .set_aliases(&account.email, [])
                .unwrap()
                .alias_names
                .is_empty()
        );
        assert!(
            store
                .account(&account.email)
                .unwrap()
                .sender_address(Some("kent@otron.com"))
                .is_err()
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn sender_names_are_per_account_and_survive_reconnection() {
        let directory =
            std::env::temp_dir().join(format!("postbird-sender-name-test-{}", std::process::id()));
        let store = AccountStore::at(directory.clone()).unwrap();
        let account = Account {
            email: "person@example.com".into(),
            display_name: "person@example.com (GOA)".into(),
            sender_name: String::new(),
            kind: AccountKind::GnomeOnlineAccounts,
            goa_id: Some("goa-1".into()),
            aliases: Vec::new(),
            alias_names: Default::default(),
        };
        store.save_goa_account(account.clone()).unwrap();
        store
            .save_goa_account(Account {
                email: "other@example.com".into(),
                ..account.clone()
            })
            .unwrap();
        store
            .set_sender_name(&account.email, "  Zoë Example  ")
            .unwrap();
        store
            .set_sender_name("other@example.com", "Other Name")
            .unwrap();
        store
            .set_aliases(&account.email, [("alias@example.com", "")])
            .unwrap();
        store.save_goa_account(account.clone()).unwrap();
        let reopened = AccountStore::at(directory.clone()).unwrap();
        let saved = reopened.account(&account.email).unwrap();
        assert_eq!(saved.sender_name, "Zoë Example");
        assert_eq!(saved.display_name, account.display_name);
        assert_eq!(saved.aliases, ["alias@example.com"]);
        for invalid in [
            "Name\r\nBcc: other@example.com",
            "Name\n",
            "\tName",
            "Name\0",
        ] {
            assert!(store.set_sender_name(&account.email, invalid).is_err());
            assert_eq!(
                store.account(&account.email).unwrap().sender_name,
                "Zoë Example"
            );
        }
        store.set_sender_name(&account.email, "   ").unwrap();
        assert!(
            reopened
                .account(&account.email)
                .unwrap()
                .sender_name
                .is_empty()
        );
        assert_eq!(
            reopened.account("other@example.com").unwrap().sender_name,
            "Other Name"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn goa_account_saves_only_its_account_id() {
        let directory = std::env::temp_dir().join(format!(
            "postbird-goa-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = AccountStore::at(directory.clone()).unwrap();
        store
            .save_goa_account(Account {
                aliases: Vec::new(),
                alias_names: Default::default(),
                sender_name: String::new(),
                email: "person@example.com".into(),
                display_name: "person@example.com (GOA)".into(),
                kind: AccountKind::GnomeOnlineAccounts,
                goa_id: Some("goa-account-123".into()),
            })
            .unwrap();
        let saved = std::fs::read_to_string(directory.join("accounts.json")).unwrap();
        assert!(saved.contains("goa-account-123"));
        assert!(!saved.contains("access_token"));
        assert_eq!(
            store.accounts().unwrap()[0].goa_id.as_deref(),
            Some("goa-account-123")
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
}
