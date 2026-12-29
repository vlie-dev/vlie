//! verdict: javac 27.0.1.1 reject h=3eea179fa3b22d06 compiler.err.illegal.text.block.open@2:28 compiler.err.illegal.text.block.open@4:4
class A { String s = """   extra spaces
                  // ^^^^^^ J00019 content-after-spaces
"""; }
//~^ J00019
