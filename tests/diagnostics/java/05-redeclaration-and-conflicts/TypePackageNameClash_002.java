//! verdict: javac 25.0.5 reject h=b304f7d165f1b52b compiler.err.pkg.clashes.with.class.of.same.name@3:1 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.clash.with.pkg.of.same.name(-,kindname.class)@7:1
// ===== file: svc.java =====
package app.service;
public class Impl {}
// ===== file: app.java =====
package app;
class service {}
//~^ J05003 type-named-like-a-package
