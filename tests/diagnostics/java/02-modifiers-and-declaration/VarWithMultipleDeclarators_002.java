//! verdict: javac 27.0.1.1 reject h=3305c2be5532700e compiler.err.restricted.type.not.allowed.compound@2:22
class C { void m() { var a = 1, b = 2, c = 3; } }
                  // ^^^ J02001 three-or-more-declarators
