//! verdict: javac 27.0.1.1 reject h=30dd04c64056413c compiler.err.illegal.start.of.type@2:19
class Foo { int x @Annotate = 5; }
               // ^ J01049 annotation-after-name
