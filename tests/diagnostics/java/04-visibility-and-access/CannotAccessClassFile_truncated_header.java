//! verdict: javac 27.0.1.1 reject h=73d5ceb36aee324a compiler.err.cant.access(compiler.misc.bad.class.file.header,-)@10:5
// A class file cut off right after its version numbers, reached through an
// on-demand import.
// ===== file: classfiles/p/Bad.class =====
cafebabe00000034
// ===== file: Use.java =====
import p.*;

class Use {
    Bad field;
    //~^ J04005 corrupt-header
}
