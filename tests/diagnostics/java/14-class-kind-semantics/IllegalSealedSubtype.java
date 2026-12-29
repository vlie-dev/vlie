//! verdict: javac 27.0.1.1 reject h=ed51629358b1dd86 compiler.err.cant.inherit.from.sealed@2:80
sealed class Shape permits Circle {} final class Circle extends Shape {} final class Square extends Shape {}
                                                                      // ^^^^^^^^^^^^^^^^^^ J14016 unlisted-subclass
