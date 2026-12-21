//! verdict: javac 25.0.5 reject h=f998132ba7dbebf6 compiler.err.illegal.start.of.expr@2:21
class Foo { int x = ; }
                 // ^ J01008 empty-initializer
