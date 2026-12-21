//! verdict: javac 25.0.5 reject h=d1972aee50419db4 compiler.err.illegal.text.block.open@2:25 compiler.err.illegal.text.block.open@4:4
class A { String s = """content
                  // ^^^ J00019 content-after-opener
"""; }
//~^ J00019
