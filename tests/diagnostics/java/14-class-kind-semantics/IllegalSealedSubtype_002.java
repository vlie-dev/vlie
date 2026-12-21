//! verdict: javac 25.0.5 reject h=9d1be805f43eb3eb compiler.err.cant.inherit.from.sealed@2:81
sealed interface Node permits Leaf {} final class Leaf implements Node {} final class Branch implements Node {}
                                                                       // ^^^^^^^^^^^^^^^^^^ J14016 unlisted-implementation
