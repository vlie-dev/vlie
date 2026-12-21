//! verdict: javac 25.0.5 reject h=56d71551faed2fae compiler.err.restricted.type.not.allowed.compound@2:22
class C { void m() { var x = 1, y = 2; } }
                  // ^^^ J02001 two-declarators
