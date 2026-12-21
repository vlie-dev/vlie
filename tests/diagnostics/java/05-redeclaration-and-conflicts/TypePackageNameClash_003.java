//! verdict: javac 25.0.5 reject h=e4e75762f0067179 compiler.err.pkg.clashes.with.class.of.same.name@3:1 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.clash.with.pkg.of.same.name(-,kindname.class)@7:1
// ===== file: inner.java =====
package org.tool.util;
public class Helper {}
// ===== file: outer.java =====
package org.tool;
class util {}
//~^ J05003 type-named-like-a-package
