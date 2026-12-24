//! tests: J33019 add-exports-from-a-system-module-without-release
//! source: 25
//! options: --add-exports java.base/jdk.internal.misc=ALL-UNNAMED --add-reads java.base=java.compiler
//! expect: none
//! verdict: javac 25.0.5 accept h=6889bfb886347855
class AddExportsWithoutRelease {
}
