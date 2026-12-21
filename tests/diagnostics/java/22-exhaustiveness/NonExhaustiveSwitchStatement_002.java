//! verdict: javac 25.0.5 reject h=0b20210fa4515e48 compiler.err.not.exhaustive.statement@3:30
sealed interface Shape permits Circle, Square, Tri {} final class Circle implements Shape {} final class Square implements Shape {} final class Tri implements Shape {}
class T { void g(Shape sh) { switch (sh) { case Circle c -> {} case Square sq -> {} } } }
                          // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J22002 sealed-subtype-missing
