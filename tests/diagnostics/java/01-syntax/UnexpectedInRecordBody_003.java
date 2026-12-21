//! verdict: javac 25.0.5 reject h=17b6256540eaf4c5 compiler.err.illegal.start.of.type@2:24
record Bar(String s) { 456 }
                    // ^^^ J01041 number-in-record-body
