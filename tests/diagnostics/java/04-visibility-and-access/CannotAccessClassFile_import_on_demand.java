//! tests: J04005 not-a-class-file
//! varies: a simple name an on-demand import gives
//! verdict: javac 27.0.1.1 reject h=98a7f8f1a5702147 compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@10:5
// ===== file: classfiles/com/example/Bad.class =====
6e6f74206120636c6173732066696c65
// ===== file: Use.java =====
import com.example.*;

class Use {
    Bad field;
    //~^ J04005 not-a-class-file
}
