//! tests: J04005 not-a-class-file
//! verdict: javac 27.0.1.1 reject h=2b64e190e1157ac0 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@7:16
// ===== file: classfiles/com/example/Bad.class =====
6e6f74206120636c6173732066696c65
// ===== file: Qualified.java =====
class Qualified {
    com.example.Bad field;
    //~^ J04005 not-a-class-file
}
