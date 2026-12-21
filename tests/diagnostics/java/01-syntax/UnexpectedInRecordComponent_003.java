//! verdict: javac 25.0.5 reject h=62f11fa242c4d479 compiler.err.illegal.start.of.type@2:21
record Bar(String s @Override) { }
                 // ^ J01037 annotation-after-component-name
