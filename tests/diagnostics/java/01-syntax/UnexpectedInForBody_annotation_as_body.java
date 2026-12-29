//! verdict: javac 27.0.1.1 reject h=f8d5b3c2a593452c compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:56 compiler.err.illegal.start.of.type@2:65
class Foo { void bar() { for (int i = 0; i < 10; i++) @Annotate } }
                                                   // ^ J01052 annotation-as-body
//                                                     ^ J06007
