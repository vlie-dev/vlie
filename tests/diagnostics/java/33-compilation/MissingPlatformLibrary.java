//! tests: J33062 missing-jdk
//! workspace-classpath: no-jdk
//! compilation: J33062
//! verdict: javac 27.0.1.1 accept h=c41c42281e80308e
// The source names no JDK type, so it holds no Error beside the finding.
class MissingPlatformLibrary { int value; }
