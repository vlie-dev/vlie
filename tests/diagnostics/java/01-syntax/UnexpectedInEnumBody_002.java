//! verdict: javac 25.0.5 reject h=017112a8282c46a8 compiler.err.enum.constant.expected@2:18
enum Foo { A, B, ++ }
              // ^^ J01038 operator-after-constants
