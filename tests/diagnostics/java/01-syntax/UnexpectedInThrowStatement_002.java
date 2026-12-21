//! verdict: javac 25.0.5 reject h=18ddfbc4414311cd compiler.err.unreported.exception.need.to.catch.or.throw@2:26 compiler.err.illegal.start.of.expr@2:32
class Foo { void bar() { throw @SuppressWarnings("all") new RuntimeException(); } }
                            // ^ J01044 annotation-before-value
