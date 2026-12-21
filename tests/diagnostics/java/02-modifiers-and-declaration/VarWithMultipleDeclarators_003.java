//! verdict: javac 25.0.5 reject h=4b655f773306be68 compiler.err.restricted.type.not.allowed.compound@2:22
class C { void m() { var x = 1, y = 2, z = 3, w = 4; } }
                  // ^^^ J02001 three-or-more-declarators
