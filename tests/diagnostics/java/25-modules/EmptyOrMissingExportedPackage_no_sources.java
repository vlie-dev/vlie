//! verdict: javac 25.0.5 reject h=720e5ac643c96f91 compiler.err.package.empty.or.not.found@4:16
// ===== file: lib/module-info.java =====
module lib {
    exports com.lib;
    //~^ J25035 module-directory-without-sources
}
