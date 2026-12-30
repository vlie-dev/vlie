//! verdict: javac 27.0.1.1 reject h=830b3aeb2888cdcb compiler.err.illegal.start.of.expr@2:28
class C { void m() { foo(@A); } }
                      // ^ J01059 annotation-as-argument
//~^^ J06005
