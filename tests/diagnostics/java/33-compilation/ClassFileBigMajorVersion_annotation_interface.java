//! tests: J33048 class-completed-by-an-annotation
//! compilation: J33048
//! verdict: javac 27.0.1.1 accept h=334683a7492afaa9 compiler.warn.big.major.version@0:0
// An annotation interface built for Java 28, named only by an annotation
// that gives no element a value, which javac completes to read it.
// ===== file: classfiles/p/Mark.class =====
cafebabe000000480007070002010006702f4d61726b0700040100106a617661
2f6c616e672f4f626a65637407000601001f6a6176612f6c616e672f616e6e6f
746174696f6e2f416e6e6f746174696f6e260100010003000100050000000000
00
// ===== file: Use.java =====
@p.Mark
class Use {}
