//! tests: J06007 own-member-in-permits
//! verdict: javac 27.0.1.1 reject h=5d8915563e507aa7 compiler.err.cant.resolve(-,kindname.class)@3:32
sealed interface Shape permits Circle, Shape.Square {
//                             ^^^^^^ J06007 own-member-in-permits
    final class Circle {}

    record Square() implements Shape {}
}
