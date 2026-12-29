//! tests: J13004 return-type-in-declaring-file
//! expect: none
//! verdict: javac 27.0.1.1 accept h=de57252542d5dc4b
// ===== file: m/Verdict.java =====
package m;

public interface Verdict {
    enum Override { KEEP, DROP }

    Override judge(String state);
}
// ===== file: p/Judge.java =====
package p;

import m.Verdict;

class Judge implements Verdict {
    @java.lang.Override
    public Override judge(String state) {
        return state.isEmpty() ? Override.KEEP : Override.DROP;
    }
}
