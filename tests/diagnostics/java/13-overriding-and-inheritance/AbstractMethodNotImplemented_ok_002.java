//! tests: J13008 inherited-member-type-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dcea64689f41f5bb
interface Implementation { class Context {} } interface ByteCodeAppender { void apply(Implementation.Context c); } class ExceptionMethod implements Implementation, ByteCodeAppender { public void apply(Context c) {} }
