//! verdict: javac 25.0.5 reject h=91cc38eda3be9ec4 compiler.err.break.outside.switch.loop@2:60
class Foo { void f() { while (true) { Runnable r = () -> { break; }; } } }
//                                                         ^^^^^^ J19001 break-in-lambda-inside-loop
