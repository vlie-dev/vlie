//! verdict: kotlinc 2.4.20 reject h=4a2317d57f08976e UNRESOLVED_REFERENCE@13:16 FUNCTION_CALL_EXPECTED@15:9 UNRESOLVED_REFERENCE@15:14
// ===== file: Bean.java =====
import java.util.List;
public class Bean {
    public List<String> getSource() { return null; }
    public void setSource(List<String> value) {}
    public int only() { return 1; }
    public Bean source(Object... value) { return this; }
}
// ===== file: Use.kt =====
class Child : Bean() {
    fun check() {
        source.missing //~ K46001
        //~^ K06004
        only.size //~ K06004
        source = mutableListOf("a")
    }
}
