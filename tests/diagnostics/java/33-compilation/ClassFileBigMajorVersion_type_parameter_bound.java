//! tests: J33048 class-completed-by-a-type-parameter-bound
//! compilation: J33048
//! verdict: javac 27.0.1.1 accept h=c9461717c26583d3 compiler.warn.big.major.version@0:0
// A class built for Java 28, named only by the bound of a type parameter,
// which javac completes with the class that declares the parameter.
// ===== file: classfiles/p/Lib.class =====
cafebabe00000048000a0a000200030700040c000500060100106a6176612f6c
616e672f4f626a6563740100063c696e69743e01000328295607000801000570
2f4c6962010004436f6465002100070002000000000001000100050006000100
090000001100010001000000052ab70001b1000000000000
// ===== file: Use.java =====
class Use<T extends p.Lib> {}
