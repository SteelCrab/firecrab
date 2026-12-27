//! Defaults for a single server, used when creating a container with a new volume.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Fixed(&'static str),
    /// Make a fresh value at creation and show it once.
    Secret,
    Ask,
}

/// The caller supplies 20 fresh bytes from the system random source.
/// A 32-symbol alphabet gives each character five independent bits.
pub fn secret(random: [u8; 20]) -> String {
    const SYMBOLS: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    random
        .into_iter()
        .map(|b| char::from(SYMBOLS[(b & 31) as usize]))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// TCP port of the main service or its web interface.
    pub inside: u16,
    /// First port to try in the sandbox.
    pub outside: u16,
    pub browser: bool,
    /// Other TCP services as (inside, outside).
    pub extra_ports: &'static [(u16, u16)],
    pub volume: Option<&'static str>,
    pub memory_mib: u32,
    pub env: &'static [(&'static str, Value)],
    /// Words after the image, only when the default command would not serve.
    pub args: &'static [&'static str],
}

fn server(port: u16, memory_mib: u32, volume: Option<&'static str>) -> Recipe {
    Recipe {
        inside: port,
        outside: port,
        browser: false,
        extra_ports: &[],
        volume,
        memory_mib,
        env: &[],
        args: &[],
    }
}

fn web(port: u16, memory_mib: u32, volume: Option<&'static str>) -> Recipe {
    Recipe {
        browser: true,
        outside: if port == 80 { 8080 } else { port },
        ..server(port, memory_mib, volume)
    }
}

/// For the catalog's pinned image. A different tag can change the data directory.
pub fn recipe(key: &str) -> Option<Recipe> {
    use Value::{Fixed, Secret};

    Some(match key {
        "postgres" => Recipe {
            env: &[("POSTGRES_PASSWORD", Secret)],
            ..server(5432, 512, Some("/var/lib/postgresql/data"))
        },
        "mysql" => Recipe {
            env: &[("MYSQL_ROOT_PASSWORD", Secret)],
            ..server(3306, 1024, Some("/var/lib/mysql"))
        },
        "mariadb" => Recipe {
            env: &[("MARIADB_ROOT_PASSWORD", Secret)],
            ..server(3306, 512, Some("/var/lib/mysql"))
        },
        "mongo" => Recipe {
            env: &[
                ("MONGO_INITDB_ROOT_USERNAME", Fixed("root")),
                ("MONGO_INITDB_ROOT_PASSWORD", Secret),
            ],
            ..server(27017, 1024, Some("/data/db"))
        },
        "redis" | "valkey" => server(6379, 256, Some("/data")),
        "nginx" => web(80, 128, Some("/usr/share/nginx/html")),
        "httpd" => web(80, 128, Some("/usr/local/apache2/htdocs")),
        "caddy" => web(80, 128, Some("/data")),
        "ghost" => Recipe {
            // Production mode needs a separate MySQL server.
            env: &[
                ("NODE_ENV", Fixed("development")),
                (
                    "database__connection__filename",
                    Fixed("/var/lib/ghost/content/data/ghost.db"),
                ),
            ],
            ..web(2368, 1024, Some("/var/lib/ghost/content"))
        },
        "gitea" => web(3000, 512, Some("/data")),
        "grafana" => Recipe {
            env: &[("GF_SECURITY_ADMIN_PASSWORD", Secret)],
            ..web(3000, 512, Some("/var/lib/grafana"))
        },
        "prometheus" => web(9090, 512, Some("/prometheus")),
        "adminer" => web(8080, 128, None),
        "mailpit" => Recipe {
            extra_ports: &[(1025, 1025)],
            env: &[("MP_DATABASE", Fixed("/data/mailpit.db"))],
            ..web(8025, 256, Some("/data"))
        },
        "n8n" => web(5678, 1024, Some("/home/node/.n8n")),
        "uptime-kuma" => web(3001, 512, Some("/app/data")),
        "vaultwarden" => web(80, 256, Some("/data")),
        "jellyfin" => web(8096, 2048, Some("/config")),
        "rabbitmq" => Recipe {
            extra_ports: &[(5672, 5672)],
            env: &[
                ("RABBITMQ_DEFAULT_USER", Fixed("admin")),
                ("RABBITMQ_DEFAULT_PASS", Secret),
            ],
            ..web(15672, 512, Some("/var/lib/rabbitmq"))
        },
        "minio" => Recipe {
            extra_ports: &[(9000, 9000)],
            env: &[
                ("MINIO_ROOT_USER", Fixed("admin")),
                ("MINIO_ROOT_PASSWORD", Secret),
            ],
            args: &["server", "/data", "--console-address", ":9001"],
            ..web(9001, 1024, Some("/data"))
        },
        "registry" => server(5000, 512, Some("/var/lib/registry")),
        "jupyter" => Recipe {
            env: &[("JUPYTER_TOKEN", Secret)],
            ..web(8888, 1024, Some("/home/jovyan/work"))
        },
        "nextcloud" => Recipe {
            env: &[
                ("SQLITE_DATABASE", Fixed("nextcloud")),
                ("NEXTCLOUD_ADMIN_USER", Fixed("admin")),
                ("NEXTCLOUD_ADMIN_PASSWORD", Secret),
                ("NEXTCLOUD_TRUSTED_DOMAINS", Fixed("localhost 127.0.0.1")),
            ],
            ..web(80, 1024, Some("/var/www/html"))
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_click_is_offered_only_for_servers_that_need_no_other_container() {
        for key in [
            "postgres",
            "mysql",
            "mariadb",
            "mongo",
            "redis",
            "valkey",
            "nginx",
            "httpd",
            "caddy",
            "ghost",
            "gitea",
            "grafana",
            "prometheus",
            "adminer",
            "mailpit",
            "n8n",
            "uptime-kuma",
            "vaultwarden",
            "jellyfin",
            "rabbitmq",
            "minio",
            "registry",
            "jupyter",
            "nextcloud",
        ] {
            let r = recipe(key).unwrap();
            assert!(
                r.outside >= 1024 && r.inside > 0 && r.memory_mib > 0,
                "{key}"
            );
            if key != "adminer" {
                assert!(r.volume.unwrap().starts_with('/'), "{key}");
            }
            for (name, value) in r.env {
                assert_ne!(value, &Value::Ask);
                if name.contains("PASS") || name.ends_with("_TOKEN") {
                    assert_eq!(value, &Value::Secret, "{name}");
                }
            }
        }
        assert_eq!(recipe("wordpress"), None);
        assert_eq!(recipe("ubuntu"), None);
        assert_eq!(recipe("unknown"), None);
    }

    #[test]
    fn local_web_interfaces_leave_the_service_port_available() {
        for (key, ui, service) in [
            ("mailpit", 8025, 1025),
            ("rabbitmq", 15672, 5672),
            ("minio", 9001, 9000),
        ] {
            let r = recipe(key).unwrap();
            assert!(r.browser);
            assert_eq!(r.inside, ui);
            assert_eq!(r.extra_ports, &[(service, service)]);
        }
        assert_eq!(
            recipe("minio").unwrap().args,
            ["server", "/data", "--console-address", ":9001"]
        );
        let site = recipe("nginx").unwrap();
        assert_eq!((site.inside, site.outside), (80, 8080));
        assert!(!recipe("registry").unwrap().browser);
    }

    #[test]
    fn data_stays_in_the_volume_for_the_selected_database() {
        let postgres = recipe("postgres").unwrap();
        assert_eq!(postgres.volume, Some("/var/lib/postgresql/data"));
        assert_eq!(postgres.env, [("POSTGRES_PASSWORD", Value::Secret)]);
        assert!(
            recipe("nextcloud")
                .unwrap()
                .env
                .contains(&("SQLITE_DATABASE", Value::Fixed("nextcloud")))
        );
        let ghost = recipe("ghost").unwrap();
        assert!(
            ghost
                .env
                .contains(&("NODE_ENV", Value::Fixed("development")))
        );
        let file = ghost
            .env
            .iter()
            .find_map(|(name, value)| match (name, value) {
                (&"database__connection__filename", Value::Fixed(path)) => Some(*path),
                _ => None,
            });
        assert_eq!(
            file.unwrap(),
            format!("{}/data/ghost.db", ghost.volume.unwrap())
        );
    }

    #[test]
    fn twenty_letters_and_digits_come_from_the_new_random_bytes() {
        let password = secret(std::array::from_fn(|i| i as u8));
        assert_eq!(password.len(), 20);
        assert!(password.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert!(password.bytes().any(|b| b.is_ascii_digit()));
        assert!(password.bytes().any(|b| b.is_ascii_alphabetic()));
        assert_ne!(password, secret([255; 20]));
    }
}
