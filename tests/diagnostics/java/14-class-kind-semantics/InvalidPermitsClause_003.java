//! verdict: javac 25.0.5 reject h=48dfe484151d75ac compiler.err.invalid.permits.clause(compiler.misc.doesnt.extend.sealed,-)@2:43 compiler.err.cant.inherit.from.sealed@2:58
class Other {} sealed class Shape permits Other {} final class Circle extends Shape {}
                                       // ^^^^^ J14040 permits-non-subclass
                                                // ^^^^^^^^^^^^^^^^^^ J14016
