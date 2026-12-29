//! verdict: javac 27.0.1.1 reject h=eb0e0c784ca0d7e0 compiler.err.annotation.value.must.be.annotation@4:10
@interface Note { String value(); }
@interface Wrapper { Note value(); }
@Wrapper("text")
//~^ J15032 non-annotation-for-annotation-element
class Holder {}
