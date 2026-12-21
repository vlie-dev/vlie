//! verdict: javac 25.0.5 reject h=3a1b1a89c03ca721 compiler.err.annotation.type.not.applicable.to.type@2:11 compiler.err.expected@2:20
class Bar<@Override> { }
                // ^ J01030 annotation-without-type-parameter
