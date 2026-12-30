//! verdict: javac 27.0.1.1 reject h=abd86e4f261b0f4a compiler.err.extraneous.semicolon@3:1 compiler.err.extraneous.semicolon@5:23
// One run of semicolons is one fault, and each run has its own.
;;;
//~^ J01083 several-semicolons-before-an-import
import java.util.List;;;
//~^ J01083 several-semicolons-before-an-import
import java.util.Map;

class Semicolons {
    List<String> names;
    Map<String, String> pairs;
}
