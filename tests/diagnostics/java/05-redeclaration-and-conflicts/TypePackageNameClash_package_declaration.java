//! tests: J05003 package-named-like-a-type
//! verdict: javac 27.0.1.1 reject h=588211013204f50e compiler.err.clash.with.pkg.of.same.name(-,kindname.class)@5:1 compiler.err.pkg.clashes.with.class.of.same.name@7:1
// ===== file: b.java =====
package com.example;
class data {}
// ===== file: a.java =====
package com.example.data;
//~^ J05003 package-named-like-a-type
class Record {}
