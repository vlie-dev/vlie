//! verdict: javac 27.0.1.1 reject h=684afde003df3174 compiler.err.expected3@2:44
class Foo { void bar(int x) { switch (x) { ++ } } }
                                        // ^^ J01042 operator-in-switch-body
