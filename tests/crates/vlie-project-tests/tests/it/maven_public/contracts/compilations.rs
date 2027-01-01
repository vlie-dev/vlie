// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_maven::pom::parse_reactor;
use vlie_sync_maven::toolchain::JarArtifact;

#[test]
fn maven_compiler_proc_property_and_execution_processor_paths_with_classifier() {
    let pom = r#"<project>
        <groupId>x</groupId><artifactId>app</artifactId><version>1</version>
        <properties>
            <maven.compiler.proc>full</maven.compiler.proc>
        </properties>
        <build>
            <directory>/tmp/app/target</directory>
            <sourceDirectory>/tmp/app/src/main/java</sourceDirectory>
            <plugins>
                <plugin>
                    <artifactId>maven-compiler-plugin</artifactId>
                    <executions>
                        <execution>
                            <id>default-compile</id>
                            <goals><goal>compile</goal></goals>
                            <configuration>
                                <annotationProcessorPaths>
                                    <annotationProcessorPath>
                                        <groupId>io.vertx</groupId>
                                        <artifactId>vertx-codegen</artifactId>
                                        <version>5.0.0</version>
                                        <classifier>processor</classifier>
                                    </annotationProcessorPath>
                                </annotationProcessorPaths>
                            </configuration>
                        </execution>
                    </executions>
                </plugin>
            </plugins>
        </build>
    </project>"#;
    let reactor = parse_reactor(pom);
    assert_eq!(reactor.len(), 1);
    let args = &reactor[0].level.options;
    assert!(
        args.iter().any(|a| a == "-proc:full"),
        "maven.compiler.proc property must emit -proc:full, got {args:?}"
    );
    assert_eq!(
        reactor[0].level.processor_path,
        [JarArtifact {
            group: "io.vertx".into(),
            artifact: "vertx-codegen".into(),
            version: "5.0.0".into(),
            classifier: Some("processor".into()),
        }],
        "execution-level annotationProcessorPaths must give the processor path, classifier included"
    );
}

#[test]
fn maven_compiler_args_verbatim_test_target_and_empty_release_override() {
    let pom = r#"<projects>
        <project>
            <groupId>x</groupId><artifactId>http</artifactId><version>1</version>
            <properties>
                <maven.compiler.release>8</maven.compiler.release>
                <maven.compiler.source>8</maven.compiler.source>
                <maven.compiler.target>8</maven.compiler.target>
            </properties>
            <build>
                <directory>/tmp/http/target</directory>
                <sourceDirectory>/tmp/http/src/main/java</sourceDirectory>
                <plugins>
                    <plugin>
                        <artifactId>maven-compiler-plugin</artifactId>
                        <configuration>
                            <release combine.self="override"/>
                        </configuration>
                        <executions>
                            <execution><id>default-compile</id><goals><goal>compile</goal>
                              </goals></execution>
                        </executions>
                    </plugin>
                </plugins>
            </build>
        </project>
        <project>
            <groupId>x</groupId><artifactId>log4j-ep</artifactId><version>1</version>
            <build>
                <directory>/tmp/log4j/target</directory>
                <sourceDirectory>/tmp/log4j/src/main/java</sourceDirectory>
                <testSourceDirectory>/tmp/log4j/src/test/java</testSourceDirectory>
                <plugins>
                    <plugin>
                        <artifactId>maven-compiler-plugin</artifactId>
                        <configuration>
                            <source>1.6</source>
                            <target>1.6</target>
                            <testSource>25</testSource>
                            <testTarget>25</testTarget>
                            <annotationProcessorPaths>
                                <path><groupId>com.google.errorprone</groupId>
                                  <artifactId>error_prone_core</artifactId>
                                  <version>2.36.0</version></path>
                            </annotationProcessorPaths>
                            <compilerArgs>
                                <arg>-Alog4j.docgen.description=Apache Log4j Core</arg>
                                <arg>-Xplugin:ErrorProne</arg>
                            </compilerArgs>
                            <testCompilerArgs>
                                <arg>-Xplugin:ErrorProne</arg>
                            </testCompilerArgs>
                        </configuration>
                        <executions>
                            <execution><id>default-compile</id><goals><goal>compile</goal>
                              </goals></execution>
                            <execution><id>default-testCompile</id><goals>
                              <goal>testCompile</goal></goals></execution>
                        </executions>
                    </plugin>
                </plugins>
            </build>
        </project>
    </projects>"#;
    let reactor = parse_reactor(pom);
    assert_eq!(reactor.len(), 2);

    // Empty `<release combine.self="override"/>` clears maven.compiler.release.
    assert_eq!(
        reactor[0].level.release, None,
        "empty <release/> must clear inherited maven.compiler.release"
    );
    assert_eq!(reactor[0].level.source, Some(8));

    // `<compilerArgs><arg>` stays a single verbatim token (never whitespace-split).
    assert!(
        reactor[1]
            .level
            .args
            .iter()
            .any(|a| a == "-Alog4j.docgen.description=Apache Log4j Core"),
        "compilerArgs <arg> must stay verbatim, got {:?}",
        reactor[1].level.args
    );

    // `test_level` honors `<testTarget>25</testTarget>` and keeps the
    // plugin-level processor path.
    let test_args = &reactor[1].test_level.options;
    assert!(
        reactor[1]
            .test_level
            .processor_path
            .iter()
            .any(|jar| jar.artifact == "error_prone_core"),
        "plugin-level annotationProcessorPaths must reach the test compilation, got {:?}",
        reactor[1].test_level.processor_path
    );
    let target_idx = test_args.iter().position(|a| a == "-target").unwrap();
    assert_eq!(
        test_args[target_idx + 1],
        "25",
        "testTarget must override main target 1.6, got {test_args:?}"
    );
}
