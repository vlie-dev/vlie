//! verdict: javac 25.0.5 reject h=27ad9d4bfa1c856c compiler.err.enum.types.not.extensible@2:78 compiler.err.cant.inherit.from.final@2:98
enum Status { OPEN, CLOSED } abstract class Base {} class Ok extends Base {} class Wrong extends Status {}
                                                                                              // ^^^^^^ J14010 class-extends-enum
                                                                                              // ^^^^^^ J13011 enum-implicitly-final
