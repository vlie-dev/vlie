//! verdict: javac 27.0.1.1 reject h=d09611bf871fceb3 compiler.err.switch.expression.no.result.expressions@2:35 compiler.err.expected2@2:55 compiler.err.not.stmt@2:56 compiler.err.switch.expression.completes.normally@2:59
class Foo { int f(int x) { return switch (x) { default 0; }; } }
                                                    // ^ J01010 value-after-default
//~^^ J20006
//~^^^ J20007
