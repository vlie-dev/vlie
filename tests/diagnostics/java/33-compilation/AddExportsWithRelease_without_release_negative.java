//! tests: J33019 add-exports-from-a-system-module-without-release
//! source: 27
//! options: --add-exports java.base/jdk.internal.misc=ALL-UNNAMED --add-reads java.base=java.compiler
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b04d9cf35398f778
class AddExportsWithoutRelease {
}
