//! verdict: javac 27.0.1.1 reject h=0dc97dec3a4eaf69 compiler.err.cant.resolve(-,kindname.class)@2:12 compiler.err.expected@2:20
class Foo<@Annotate> { }
                // ^ J01030 annotation-without-type-parameter
//         ^ J06007
