//! verdict: javac 27.0.1.1 reject h=5588851926693aa6 compiler.err.invalid.permits.clause(compiler.misc.class.is.not.sealed,-)@2:13
class Shape permits Circle {}
//~^ J14015 permits-on-unsealed-class
final class Circle extends Shape {}
