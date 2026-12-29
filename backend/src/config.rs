use std::{collections::BTreeSet, env, path::PathBuf};

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub bind: String,
    pub frontend: PathBuf,
    pub auth_enabled: bool,
    pub local_owner: String,
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_endpoint: String,
    pub resource: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub public_url: String,
    pub allowed_emails: BTreeSet<String>,
    pub admin_emails: BTreeSet<String>,
    pub session_seconds: i64,
    pub session_secret: String,
}

fn setting(name: &str, fallback: &str) -> String {
    env::var(name).unwrap_or_else(|_| fallback.to_owned())
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let issuer = setting("PASSI_ISSUER", "https://passi.cloud/openidc")
            .trim_end_matches('/')
            .to_owned();
        let egress = setting("PASSI_EGRESS_BASE_URL", "");
        let endpoint = |name: &str, suffix: &str| {
            let public = setting(name, &format!("{issuer}{suffix}"));
            if !egress.is_empty() && public.starts_with("https://passi.cloud/") {
                public.replacen(
                    "https://passi.cloud",
                    &format!("{}/passi", egress.trim_end_matches('/')),
                    1,
                )
            } else {
                public
            }
        };
        let auth_enabled = matches!(
            setting("PASSI_AUTH_ENABLED", "1").to_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        );
        let allowed_emails = setting("PASSI_ALLOWED_EMAILS", "")
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<BTreeSet<_>>();
        let admin_emails = setting("PASSI_ADMIN_EMAILS", "admin@passi.cloud")
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect::<BTreeSet<_>>();
        let config = Self {
            database_url: setting(
                "DATABASE_URL",
                "postgresql://finance:finance@localhost/finance",
            )
            .replace("postgresql+asyncpg://", "postgresql://"),
            bind: setting("BIND_ADDRESS", "127.0.0.1:8000"),
            frontend: setting("FRONTEND_DIR", "../frontend-dist").into(),
            auth_enabled,
            local_owner: setting("PASSI_LOCAL_OWNER_ID", "local")
                .trim()
                .to_lowercase(),
            authorization_endpoint: setting(
                "PASSI_AUTHORIZATION_ENDPOINT",
                &format!("{issuer}/login"),
            ),
            token_endpoint: endpoint("PASSI_TOKEN_ENDPOINT", "/connect/token"),
            jwks_endpoint: endpoint("PASSI_JWKS_ENDPOINT", "/.well-known/jwks"),
            issuer,
            resource: setting("PASSI_RESOURCE", "https://finance.passi.cloud/mcp"),
            client_id: setting("PASSI_CLIENT_ID", ""),
            client_secret: setting("PASSI_CLIENT_SECRET", ""),
            redirect_uri: setting(
                "PASSI_REDIRECT_URI",
                "https://finance.passi.cloud/auth/callback",
            ),
            public_url: setting("APP_PUBLIC_URL", "https://finance.passi.cloud")
                .trim_end_matches('/')
                .to_owned(),
            allowed_emails,
            admin_emails,
            session_secret: setting("PASSI_SESSION_SECRET", ""),
            session_seconds: setting("PASSI_SESSION_MAX_AGE_SECONDS", "1209600")
                .parse()
                .map_err(|_| "Invalid session lifetime")?,
        };
        if config.auth_enabled && (config.allowed_emails.is_empty() || config.client_id.is_empty())
        {
            return Err("PASSI_ALLOWED_EMAILS and PASSI_CLIENT_ID are required".into());
        }
        if config.session_seconds <= 0 || config.local_owner.is_empty() {
            return Err("Invalid session/owner configuration".into());
        }
        if config.auth_enabled && config.session_secret.is_empty() {
            return Err("PASSI_SESSION_SECRET is required".into());
        }
        let public =
            reqwest::Url::parse(&config.public_url).map_err(|_| "Invalid APP_PUBLIC_URL")?;
        if !matches!(public.scheme(), "http" | "https")
            || public.host_str().is_none()
            || !public.username().is_empty()
            || public.password().is_some()
            || public.path() != "/"
            || public.query().is_some()
            || public.fragment().is_some()
        {
            return Err("APP_PUBLIC_URL must be an HTTP(S) origin".into());
        }
        Ok(config)
    }
}
