//! release: 16
//! tests: J27003 sealed-modifier-without-permits
//! verdict: javac 27.0.1.1 reject h=438564e1c7143455 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@4:17 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:24
public abstract sealed class Shape {}
//              ^^^^^^ J27003 sealed-modifier-without-permits
//~^^ J05009

final class Square extends Shape {}
