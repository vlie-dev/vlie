//! tests: J29003 arguments-of-the-target
//! xlint: -XDfind=diamond
//! verdict: javac 27.0.1.1 accept h=2a7de6704222b9c9 compiler.warn.diamond.redundant.args@7:36 compiler.warn.diamond.redundant.args@11:49
import java.util.ArrayList;

class Lists<X> {
    Lists<String> field = new Lists<String>();
//~^ J29003 arguments-of-the-target

    void run() {
        ArrayList<Integer> local = new ArrayList<Integer>();
//~^ J29003 arguments-of-the-target
    }
}
