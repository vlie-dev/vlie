//! tests: J15032 nested-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=deef306c89ac99e5
@interface Note { String value(); }
@interface Wrapper { Note value(); }
@interface Wrappers { Note[] value(); }
@Wrapper(@Note("text"))
@Wrappers({@Note("a"), @Note("b")})
class Holder {}
