//! tests: J25047 sibling-compilations-source-path
//! expect: none
//! module-options: :app -sourcepath sourcepath/named
//! module-options: :other -sourcepath sourcepath/plain
//! verdict: javac 27.0.1.1 reject h=67247c2664d531b3 compiler.err.file.sb.on.source.or.patch.path.for.module@14:1
// ===== file: sourcepath/named/module-info.java =====
module m { }
// ===== file: sourcepath/plain/r/Unused.java =====
package r;

class Unused { }
// ===== file: app/q/App.java =====
// MODULE: :app ->
package q;

class App { }
// ===== file: other/q/Other.java =====
// MODULE: :other ->
// The descriptor is on the source path of `:app` alone, so this compilation
// is the unnamed module's.
package q;

class Other { }
