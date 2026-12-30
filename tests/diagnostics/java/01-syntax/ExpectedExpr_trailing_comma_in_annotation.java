//! verdict: javac 27.0.1.1 reject h=041bc3d075c0dee2 compiler.err.illegal.start.of.expr@4:18
@interface Label { int value(); }

@Label(value = 1,)
//~^ J01008 trailing-comma-in-annotation
class A {}
