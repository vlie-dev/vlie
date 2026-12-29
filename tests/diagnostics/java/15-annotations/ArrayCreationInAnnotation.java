//! verdict: javac 27.0.1.1 reject h=7f953ac9f159ff75 compiler.err.new.not.allowed.in.annotation@3:13
@interface Counts { int[] value(); }
@Counts(new int[] { 1, 2, 3 })
//~^ J15033 array-creation-for-array-element
class Holder {}
