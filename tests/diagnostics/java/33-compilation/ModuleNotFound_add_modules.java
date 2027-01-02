//! tests: J25001 add-modules-names-an-absent-module
//! options: --add-modules noSuch,other --limit-modules java.base,noSuch
//! compilation: J25001 J25001
//! verdict: javac 27.0.1.1 reject h=d9399c6e2e117541 compiler.err.module.not.found@0:0 compiler.err.module.not.found@0:0
// javac reports noSuch once for both options.
class AbsentRoot {
}
