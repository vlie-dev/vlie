//! verdict: javac 27.0.1.1 reject h=fd290f3d459c7465 compiler.err.unreported.exception.need.to.catch.or.throw@2:26 compiler.err.illegal.start.of.expr@2:32
class Foo { void bar() { throw @Annotate new Exception(); } }
                            // ^ J01044 annotation-before-value
