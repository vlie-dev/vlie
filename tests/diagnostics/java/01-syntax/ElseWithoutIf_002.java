//! verdict: javac 27.0.1.1 reject h=0b6c5303bc4affbd compiler.err.else.without.if@2:35
class Foo { void f() { int x = 0; else x = 1; } }
                               // ^^^^ J01071 else-after-non-if-statement
