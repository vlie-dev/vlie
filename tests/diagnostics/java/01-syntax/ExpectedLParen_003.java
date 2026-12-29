//! verdict: javac 27.0.1.1 reject h=00d567e4c751ccec compiler.err.expected@2:37 compiler.err.expected@2:39
class Foo { void bar(int x) { switch x { case 1 -> {} } } }
                                 // ^ J01022 switch-without-parenthesis
                                   // ^ J01002
