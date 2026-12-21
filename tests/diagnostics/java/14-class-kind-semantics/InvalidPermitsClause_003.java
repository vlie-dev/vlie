//! verdict: javac 25.0.5 reject h=cd2c89d608201d12 compiler.err.invalid.permits.clause(compiler.misc.doesnt.extend.sealed,-)@2:43 compiler.err.cant.inherit.from.sealed@2:58
class Other {} sealed class Shape permits Other {} final class Circle extends Shape {}
                                       // ^^^^^ J14015 permits-non-subclass
                                                // ^^^^^^^^^^^^^^^^^^ J14016
