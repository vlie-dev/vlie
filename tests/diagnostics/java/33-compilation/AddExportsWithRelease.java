//! tests: J33019 add-exports-from-a-system-module-with-release
//! release: 11
//! options: --add-exports java.base/jdk.internal.misc=ALL-UNNAMED
//! compilation: J33019
//! verdict: javac 27.0.1.1 reject h=f1452b03c847209c compiler.err.add.exports.with.release@0:0
class AddExportsRelease {
}
