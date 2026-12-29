//! verdict: javac 27.0.1.1 reject h=de2bd677d10326fd compiler.err.illegal.start.of.expr@4:18
@interface Label { int value(); }

@Label(value = 1,)
//~^ J01008
class A {}
