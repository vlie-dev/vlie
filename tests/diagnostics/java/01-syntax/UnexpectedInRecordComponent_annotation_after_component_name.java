//! verdict: javac 25.0.5 reject h=b3b62575ac9c90d6 compiler.err.illegal.start.of.type@2:18
record Foo(int x @Annotate) { }
              // ^ J01037 annotation-after-component-name
