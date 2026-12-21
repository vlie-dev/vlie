//! verdict: javac 25.0.5 reject h=f7c364f71404ba47 compiler.err.not.exhaustive@3:42
sealed interface Shape permits Circle, Square {} final class Circle implements Shape {} final class Square implements Shape {}
class T { String area(Shape sh) { return switch (sh) { case Circle c -> "c"; }; } }
                                      // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22001 sealed-subtype-missing
