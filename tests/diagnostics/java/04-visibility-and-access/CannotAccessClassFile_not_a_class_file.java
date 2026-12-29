//! tests: J04005 not-a-class-file
//! verdict: javac 25.0.5 reject h=d4d124f61469ee48 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@7:16
// ===== file: classfiles/com/example/Bad.class =====
6e6f74206120636c6173732066696c65
// ===== file: Qualified.java =====
class Qualified {
    com.example.Bad field;
    //~^ J04005 not-a-class-file

    void m() {
        com.example.Bad local = null;
        //~^ J04005 not-a-class-file
    }
}
