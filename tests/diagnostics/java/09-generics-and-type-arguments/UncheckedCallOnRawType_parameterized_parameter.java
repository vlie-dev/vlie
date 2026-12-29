//! tests: J09013 parameterized-parameter-through-raw-receiver
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=d7498e6e76977bfd compiler.warn.unchecked.call.mbr.of.raw.type@25:20 compiler.warn.unchecked.call.mbr.of.raw.type@27:16 compiler.warn.unchecked.call.mbr.of.raw.type@29:19
// ===== file: classpath/lib/p/Box.java =====
package p;

import java.util.List;

public class Box<T> {
    public void strings(List<String> names) {}
    public void any(List<?> items) {}
    public void arrays(List<String>[] lists) {}
    public void plain(String name) {}
    public void raw(List names) {}
}
// ===== file: q/Use.java =====
package q;

import java.util.List;
import p.Box;

class Use {
    @SuppressWarnings("rawtypes")
    void run(Box box, List<String> names, List<String>[] lists) {
        box.strings(names);
//                 ^ J09013 parameterized-parameter-through-raw-receiver
        box.any(names);
//             ^ J09013 parameterized-parameter-through-raw-receiver
        box.arrays(lists);
//                ^ J09013 parameterized-parameter-through-raw-receiver
        box.plain("x");
        box.raw(names);
    }
}
