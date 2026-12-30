//! verdict: javac 27.0.1.1 reject h=a52c57eee851dd27 compiler.err.enum.types.not.extensible@2:27 compiler.err.cant.inherit.from.final@2:45
enum Color { RED, GREEN } class Bad extends Color {}
                                         // ^^^^^ J14010 class-extends-enum
                                         // ^^^^^ J13011 enum-implicitly-final
