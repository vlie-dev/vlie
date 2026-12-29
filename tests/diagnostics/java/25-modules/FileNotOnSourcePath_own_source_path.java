//! tests: J25047 own-source-path
//! module-options: :app -sourcepath sourcepath/named
//! module-options: :other -sourcepath sourcepath/plain
//! verdict: javac 27.0.1.1 reject h=5e32653a228f9922 compiler.err.file.sb.on.source.or.patch.path.for.module@18:1
// ===== file: sourcepath/named/module-info.java =====
module m { }
// ===== file: sourcepath/plain/r/Unused.java =====
package r;

class Unused { }
// ===== file: other/q/Other.java =====
// MODULE: :other ->
package q;

class Other { }
// ===== file: app/q/App.java =====
// MODULE: :app ->
package q; //~ J25047 own-source-path

class App { }
