//! verdict: javac 25.0.5 reject h=8689fb1085e5a395 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.duplicate.class@7:1
// ===== file: First.java =====
package com.app;
public class Service {}
// ===== file: Second.java =====
package com.app;
class Service { void run() {} }
//~^ J05001 two-files-one-module
