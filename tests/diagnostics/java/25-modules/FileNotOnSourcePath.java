//! tests: J25047 descriptor-on-source-path
//! verdict: javac 27.0.1.1 reject h=b4f594ab5baa9ecd compiler.err.file.sb.on.source.or.patch.path.for.module@6:1
// ===== file: sourcepath/module-info.java =====
module m { }
// ===== file: FileShouldBeOnSourcePathOrModulePath.java =====
public class FileShouldBeOnSourcePathOrModulePath {
//~^ J25047 descriptor-on-source-path
}
