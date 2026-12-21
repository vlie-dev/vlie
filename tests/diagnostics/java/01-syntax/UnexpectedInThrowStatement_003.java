//! verdict: javac 25.0.5 reject h=15e408ac0e103576 compiler.err.unreported.exception.need.to.catch.or.throw@2:26 compiler.err.illegal.start.of.expr@2:32
class Foo { void bar() { throw @Override new Error(); } }
                            // ^ J01044 annotation-before-value
