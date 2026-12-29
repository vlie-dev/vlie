//! tests: J30002 use-of-deprecated-member-or-type
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=d358b07872d28e7c compiler.warn.has.been.deprecated@26:5 compiler.warn.has.been.deprecated@30:9 compiler.warn.has.been.deprecated@32:15 compiler.warn.has.been.deprecated@34:27
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    @Deprecated
    public Legacy() {}

    @Deprecated
    public void dep() {}

    @Deprecated
    public int field;
}
// ===== file: p/Old.java =====
package p;

@Deprecated
public class Old {}
// ===== file: p/Use.java =====
package p;

class Use {
    Old held;
    //~^ J30002 use-of-deprecated-member-or-type

    void run(Legacy legacy) {
        new Legacy();
        //~^ J30002 use-of-deprecated-member-or-type
        legacy.dep();
        //~^ J30002 use-of-deprecated-member-or-type
        int value = legacy.field;
        //~^ J30002 use-of-deprecated-member-or-type
    }
}
