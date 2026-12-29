//! verdict: javac 27.0.1.1 reject h=81793db0bcb24e11 compiler.err.annotation.not.valid.for.type@3:8
@interface Count { int value(); }
@Count(@Deprecated)
//~^ J15004 annotation-for-non-annotation-element
class Holder {}
