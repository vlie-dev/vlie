//! verdict: javac 27.0.1.1 reject h=0c4e1feba2ba1221 compiler.err.expected3@2:44
class Foo { void bar(int x) { switch (x) { 123 } } }
                                        // ^^^ J01042 number-in-switch-body
