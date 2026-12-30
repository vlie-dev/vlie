//! tests: J04005 not-a-class-file
//! varies: a local is the first use of an unreadable class
//! verdict: javac 27.0.1.1 reject h=77a3797fefa82d29 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@9:20
// ===== file: classfiles/com/example/Bad.class =====
6e6f74206120636c6173732066696c65
// ===== file: QualifiedLocal.java =====
class QualifiedLocal {
    void m() {
        com.example.Bad local = null;
        //~^ J04005 not-a-class-file
    }
}
