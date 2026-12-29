//! tests: J04001 accessible-overload-applies
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cb40d6ae39a5f3cc
// ===== file: icons/IconSet.java =====
package icons;
public class IconSet {
    public static final IconSet icons = new IconSet();
    public String byClassSpec(Object spec) { return byClassSpec(spec.toString()); }
    private String byClassSpec(String spec) { return spec; }
    public static String of(Object o) { return ""; }
    static String of(String s) { return s; }
}
// ===== file: app/Use.java =====
package app;
import icons.IconSet;
class Use {
    String run(String guess) {
        return IconSet.icons.byClassSpec(guess) + IconSet.of(guess);
    }
}
