//! verdict: javac 27.0.1.1 reject h=783aa75aca7aac53 compiler.err.cant.inherit.from.sealed@5:1 compiler.err.cant.inherit.from.sealed@6:7
// ===== file: Shape.java =====
enum Shape { SQUARE { }, CIRCLE }
// ===== file: Bad.java =====
class Bad extends Shape {} //~ J14016 subclass-of-sealed-enum-in-another-file
final class Worse extends Shape {} //~ J14016 subclass-of-sealed-enum-in-another-file
