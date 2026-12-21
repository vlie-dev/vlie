//! verdict: javac 25.0.5 reject h=b48a63ff549dd4cb compiler.err.cant.inherit.from.sealed@2:74
sealed class Base permits Only {} final class Only extends Base {} final class Other extends Base {}
                                                                // ^^^^^^^^^^^^^^^^ J14016 unlisted-subclass
