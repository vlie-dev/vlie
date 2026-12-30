// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A proxy that needs a password, a repository behind it that needs
//! credentials and whose certificate a private authority signed, and the
//! Maven and Gradle builds that resolve one library from it. The library's
//! tests and the client's share this file.

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const PROXY_PASSWORD: &str = "pr0xy-s3cret";
pub const REPOSITORY_PASSWORD: &str = "rep0-s3cret";
pub const WRONG_PASSWORD: &str = "wr0ng-s3cret";
pub const HOST: &str = "repo.vlie.test";
const STORE_PASSWORD: &str = "changeit";

/// Every form a fixture's credential takes: each password as written, and
/// each login as a basic authorization header carries it.
pub const SECRETS: [&str; 7] = [
    PROXY_PASSWORD,
    REPOSITORY_PASSWORD,
    WRONG_PASSWORD,
    // proxy-user:pr0xy-s3cret
    "cHJveHktdXNlcjpwcjB4eS1zM2NyZXQ=",
    // proxy-user:wr0ng-s3cret
    "cHJveHktdXNlcjp3cjBuZy1zM2NyZXQ=",
    // repo-user:rep0-s3cret
    "cmVwby11c2VyOnJlcDAtczNjcmV0",
    // repo-user:wr0ng-s3cret
    "cmVwby11c2VyOndyMG5nLXMzY3JldA==",
];

/// Where `PATH` finds the program `name`.
pub fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// The JDK whose `java`, `keytool` and `jar` the tests run.
pub fn java_home() -> Option<PathBuf> {
    let home = std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let java = on_path("java")?.canonicalize().ok()?;
            Some(java.parent()?.parent()?.to_path_buf())
        })?;
    home.join("bin/keytool").is_file().then_some(home)
}

fn run(command: &mut Command) {
    let output = command.output().expect("the tool starts");
    assert!(output.status.success(), "{command:?}: {output:?}");
}

/// A Unix fixture directory as a local Maven repository URL. Escaping
/// path bytes also keeps XML punctuation out of the settings file.
fn local_repository_url(path: &Path) -> String {
    let path = path.canonicalize().expect("fixture");
    let mut url = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            url.push(char::from(byte));
        } else {
            write!(url, "%{byte:02X}").expect("writing a String");
        }
    }
    url
}

/// The proxy and repository, with the trust store that knows their authority.
pub struct Network {
    pub dir: tempfile::TempDir,
    java: PathBuf,
    server: Child,
    port: u16,
    repositories: AtomicUsize,
    gradle_homes: AtomicUsize,
}

impl Drop for Network {
    fn drop(&mut self) {
        self.server.kill().ok();
        self.server.wait().ok();
    }
}

impl Network {
    /// A certificate authority, a server certificate it signed, a repository
    /// holding a parent POM and a library, and the servers in front of it.
    pub fn start(java: &Path) -> Self {
        let dir = tempfile::tempdir().expect("fixture");
        let root = dir.path();
        certificates(java, root);
        publish(java, root);
        let source = root.join("Servers.java");
        fs::write(&source, include_str!("Servers.java")).expect("fixture");
        let mut server = Command::new(java.join("bin/java"))
            .arg(source)
            .arg(root.join("repository"))
            .arg(root.join("server.p12"))
            .arg(STORE_PASSWORD)
            .arg(format!("proxy-user:{PROXY_PASSWORD}"))
            .arg(format!("repo-user:{REPOSITORY_PASSWORD}"))
            .arg(HOST)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the servers start");
        let mut line = String::new();
        BufReader::new(server.stdout.take().expect("fixture"))
            .read_line(&mut line)
            .expect("fixture");
        let port = line.trim().parse().expect("the servers print their port");
        Self {
            dir,
            java: java.to_path_buf(),
            server,
            port,
            repositories: AtomicUsize::new(0),
            gradle_homes: AtomicUsize::new(0),
        }
    }

    /// The proxy variable a shell behind this proxy exports.
    pub fn proxy_variable(&self) -> (&'static str, String) {
        (
            "https_proxy",
            format!("http://proxy-user:{PROXY_PASSWORD}@127.0.0.1:{}", self.port),
        )
    }

    fn settings_xml(&self) -> PathBuf {
        self.dir.path().join("settings.xml")
    }

    /// Writes the user's Maven settings with these passwords.
    pub fn write_maven_settings(&self, proxy: &str, repository: &str) {
        // A missing or refused private artifact must not turn this test into
        // a real request to Maven Central. Keep Central's repository id so
        // Maven can still read the prewarmed plugins from its local tail.
        let central = self.dir.path().join("empty-central");
        fs::create_dir_all(&central).expect("fixture");
        fs::write(
            self.settings_xml(),
            format!(
                "<settings><proxies><proxy><protocol>https</protocol><host>127.0.0.1</host>\
                 <port>{}</port><username>proxy-user</username><password>{proxy}</password>\
                 </proxy></proxies><servers><server><id>private</id><username>repo-user</username>\
                 <password>{repository}</password></server></servers>\
                 <mirrors><mirror><id>central</id><mirrorOf>central</mirrorOf>\
                 <url>{}</url></mirror></mirrors></settings>",
                self.port,
                local_repository_url(&central)
            ),
        )
        .expect("fixture");
    }

    /// The variables of a shell that builds with Maven. Each call names a
    /// local repository of its own, so that every sync downloads; the plugins
    /// come from the user's.
    pub fn maven_variables(&self, trust: bool) -> Vec<(&'static str, String)> {
        let local = self.dir.path().join(format!(
            "local-{}",
            self.repositories.fetch_add(1, Ordering::Relaxed)
        ));
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let mut options = format!(
            "-Dmaven.repo.local={} -Dmaven.repo.local.tail={}",
            local.display(),
            home.unwrap_or_default().join(".m2/repository").display()
        );
        if trust {
            options = format!(
                "{options} -Djavax.net.ssl.trustStore={} \
                 -Djavax.net.ssl.trustStorePassword={STORE_PASSWORD}",
                self.dir.path().join("trust.p12").display()
            );
        }
        vec![
            ("JAVA_HOME", self.java.display().to_string()),
            ("MAVEN_OPTS", options),
            (
                "MAVEN_ARGS",
                format!("-s {}", self.settings_xml().display()),
            ),
        ]
    }

    /// The user home the last settings were written to.
    fn gradle_user_home(&self) -> PathBuf {
        let written = self.gradle_homes.load(Ordering::Relaxed);
        self.dir.path().join(format!("gradle-home-{written}"))
    }

    /// Writes the user's `gradle.properties` with these passwords, in a user
    /// home of its own: one a sync has used holds the library, and the next
    /// would download nothing.
    pub fn write_gradle_settings(&self, proxy: &str, repository: &str, trust: bool) {
        let trust = if trust {
            format!(
                "systemProp.javax.net.ssl.trustStore={}\n\
                 systemProp.javax.net.ssl.trustStorePassword={STORE_PASSWORD}\n",
                self.dir.path().join("trust.p12").display()
            )
        } else {
            String::new()
        };
        self.gradle_homes.fetch_add(1, Ordering::Relaxed);
        let home = self.gradle_user_home();
        vlie_test_support::seed_gradle_user_home(&home).expect("seed Gradle user home");
        fs::create_dir_all(&home).expect("fixture");
        fs::write(
            home.join("gradle.properties"),
            format!(
                "org.gradle.daemon=false\n\
                 org.gradle.workers.max=1\n\
                 org.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1\n\
                 systemProp.https.proxyHost=127.0.0.1\nsystemProp.https.proxyPort={}\n\
                 systemProp.https.proxyUser=proxy-user\nsystemProp.https.proxyPassword={proxy}\n\
                 repoUser=repo-user\nrepoPassword={repository}\n{trust}",
                self.port
            ),
        )
        .expect("fixture");
    }

    /// The variables of a shell that builds with Gradle.
    pub fn gradle_variables(&self) -> Vec<(&'static str, String)> {
        vec![
            ("JAVA_HOME", self.java.display().to_string()),
            (
                "GRADLE_USER_HOME",
                self.gradle_user_home().display().to_string(),
            ),
        ]
    }
}

fn certificates(java: &Path, root: &Path) {
    let keytool = |arguments: &str| {
        run(Command::new(java.join("bin/keytool"))
            .args(arguments.split_whitespace())
            .args(["-storepass", STORE_PASSWORD])
            .current_dir(root));
    };
    keytool(
        "-genkeypair -alias ca -keyalg RSA -keysize 2048 -dname CN=VlieTestCA \
         -ext bc:c=ca:true -validity 30 -keystore ca.p12",
    );
    keytool(
        "-genkeypair -alias server -keyalg RSA -keysize 2048 -dname CN=repo.vlie.test \
         -validity 30 -keystore server.p12",
    );
    keytool("-certreq -alias server -keystore server.p12 -file server.csr");
    keytool(
        "-gencert -alias ca -keystore ca.p12 -infile server.csr -outfile server.crt \
         -ext san=dns:repo.vlie.test -validity 30 -rfc",
    );
    keytool("-exportcert -alias ca -keystore ca.p12 -file ca.crt -rfc");
    keytool("-importcert -noprompt -alias ca -file ca.crt -keystore server.p12");
    keytool("-importcert -noprompt -alias server -file server.crt -keystore server.p12");
    let trust = root.join("trust.p12");
    fs::copy(java.join("lib/security/cacerts"), &trust).expect("fixture");
    let mut permissions = fs::metadata(&trust).expect("fixture").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut permissions, 0o600);
    fs::set_permissions(&trust, permissions).expect("fixture");
    keytool("-importcert -noprompt -alias vlie-test -file ca.crt -keystore trust.p12");
}

/// The parent POM and the library of the repository.
fn publish(java: &Path, root: &Path) {
    let publish = |artifact: &str, packaging: &str| {
        let at = root.join("repository/com/acme").join(artifact).join("1.0");
        fs::create_dir_all(&at).expect("fixture");
        fs::write(
            at.join(format!("{artifact}-1.0.pom")),
            format!(
                "<project><modelVersion>4.0.0</modelVersion><groupId>com.acme</groupId>\
                 <artifactId>{artifact}</artifactId><version>1.0</version>\
                 <packaging>{packaging}</packaging></project>"
            ),
        )
        .expect("fixture");
        at
    };
    publish("parent", "pom");
    let library = publish("lib", "jar");
    let classes = root.join("classes");
    fs::create_dir_all(classes.join("com/acme")).expect("fixture");
    fs::write(classes.join("com/acme/marker"), "").expect("fixture");
    run(Command::new(java.join("bin/jar"))
        .arg("cf")
        .arg(library.join("lib-1.0.jar"))
        .arg("-C")
        .arg(&classes)
        .arg("."));
}

/// A Maven project whose parent has `version` and whose library comes from
/// the private repository. The model and lifecycle plugins match the versions
/// prewarmed by `xtask maven-test-repository`; none of their versions or
/// metadata depends on the network during the private repository tests.
pub fn maven_pom(parent_version: &str) -> String {
    format!(
        "<project><modelVersion>4.0.0</modelVersion>\
         <parent><groupId>com.acme</groupId><artifactId>parent</artifactId>\
         <version>{parent_version}</version><relativePath/></parent><artifactId>app</artifactId>\
         <repositories><repository><id>private</id><url>https://{HOST}/</url></repository>\
         </repositories><dependencies><dependency><groupId>com.acme</groupId>\
         <artifactId>lib</artifactId><version>1.0</version></dependency></dependencies>\
         <build><plugins>\
         <plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-help-plugin</artifactId>\
         <version>3.5.1</version></plugin>\
         <plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-dependency-plugin</artifactId>\
         <version>3.8.1</version></plugin>\
         <plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-compiler-plugin</artifactId>\
         <version>3.13.0</version></plugin>\
         <plugin><groupId>org.apache.maven.plugins</groupId><artifactId>maven-resources-plugin</artifactId>\
         <version>3.3.1</version><executions>\
         <execution><id>default-resources</id><phase>none</phase></execution>\
         <execution><id>default-testResources</id><phase>none</phase></execution>\
         </executions></plugin></plugins></build>\
         </project>"
    )
}

/// The files of a Gradle project whose one library comes from the private
/// repository.
pub fn gradle_files() -> [(&'static str, String); 3] {
    [
        ("settings.gradle", "rootProject.name = 'app'\n".to_owned()),
        (
            "build.gradle",
            format!(
                "plugins {{ id 'java' }}\n\
                 repositories {{ maven {{ url = 'https://{HOST}/'\n\
                 credentials {{ username = providers.gradleProperty('repoUser').get()\n\
                 password = providers.gradleProperty('repoPassword').get() }} }} }}\n\
                 dependencies {{ implementation 'com.acme:lib:1.0' }}\n"
            ),
        ),
        (
            "src/main/java/app/App.java",
            "package app; class App {}\n".to_owned(),
        ),
    ]
}
