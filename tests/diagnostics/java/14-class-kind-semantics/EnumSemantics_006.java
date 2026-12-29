//! verdict: javac 27.0.1.1 reject h=f735fe17c506c0b2 compiler.err.non.sealed.sealed.or.final.expected@2:35
enum Shape { SQUARE { }, CIRCLE } class Bad extends Shape {}
                               // ^ J14018 enum-with-constant-body-extended
