//! verdict: javac 27.0.1.1 reject h=4b85cbf4b013b685 compiler.err.illegal.start.of.type@2:19
class Foo extends { }
               // ^ J01011 empty-class-extends
