//! tests: J04005 not-a-class-file
//! varies: a simple name of a class of the file's own package
//! verdict: javac 27.0.1.1 reject h=34bd4272213449fd compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@10:5
// ===== file: classfiles/com/example/Bad.class =====
6e6f74206120636c6173732066696c65
// ===== file: com/example/Use.java =====
package com.example;

class Use {
    Bad field;
    //~^ J04005 not-a-class-file
}
