//! verdict: javac 27.0.1.1 reject h=9423b3ba5954da84 compiler.err.enum.types.not.extensible@3:7 compiler.err.enum.types.not.extensible@5:12
enum Shape { SQUARE { }, CIRCLE }
final class Square extends Shape {}
//                         ^ J14010 closed-subclass-of-sealed-enum
non-sealed class Circle extends Shape {}
//                              ^ J14010 closed-subclass-of-sealed-enum
