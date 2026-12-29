//! tests: J30001 use-of-source-declaration-for-removal
//! verdict: javac 27.0.1.1 accept h=0f2974bce1f5b667 compiler.warn.has.been.deprecated.for.removal@28:5 compiler.warn.has.been.deprecated.for.removal@30:10 compiler.warn.has.been.deprecated.for.removal@35:9 compiler.warn.has.been.deprecated.for.removal@37:9 compiler.warn.has.been.deprecated.for.removal@39:26
// ===== file: p/Old.java =====
package p;

@Deprecated(forRemoval = true)
public class Old {
    public static void fine() {}
}
// ===== file: p/Legacy.java =====
package p;

public class Legacy {
    public Legacy() {}

    @Deprecated(forRemoval = true)
    public Legacy(int x) {}

    @Deprecated(forRemoval = true)
    public static int GONE = 1;
}
// ===== file: p/Use.java =====
package p;

import java.util.List;

class Use {
    Old held;
    //~^ J30001 use-of-source-declaration-for-removal
    List<Old> list;
    //~^ J30001 use-of-source-declaration-for-removal

    @Deprecated
    void run() {
        Old.fine();
        //~^ J30001 use-of-source-declaration-for-removal
        new Legacy(1);
        //~^ J30001 use-of-source-declaration-for-removal
        int gone = Legacy.GONE;
        //~^ J30001 use-of-source-declaration-for-removal
    }
}
