//! verdict: javac 27.0.1.1 reject h=2e062731b7d6c607 compiler.err.expected3@2:44 compiler.err.expected3@2:45
class Foo { void bar(int x) { switch (x) { @Annotate } } }
                                        // ^ J01042 annotation-in-switch-body
