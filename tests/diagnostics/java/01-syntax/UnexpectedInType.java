//! verdict: javac 27.0.1.1 reject h=4fc24cf099f769a9 compiler.err.cant.resolve(-,kindname.class)@2:12 compiler.err.expected@2:20
class Foo<@Annotate> { }
                // ^ J01030 annotation-without-type-parameter
