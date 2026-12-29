//! verdict: javac 27.0.1.1 reject h=18e30f40dc3e8e19 compiler.err.pkg.clashes.with.class.of.same.name@3:1 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.clash.with.pkg.of.same.name(-,kindname.class)@7:1
// ===== file: a.java =====
package com.example.data;
public class Record {}
// ===== file: b.java =====
package com.example;
class data {}
//~^ J05003 type-named-like-a-package
