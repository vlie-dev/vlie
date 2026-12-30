//! verdict: kotlinc 2.5.0 accept h=a119ebf929e0d753 RETURN_VALUE_NOT_USED@21:39 RETURN_VALUE_NOT_USED@22:36
// ===== file: q/J.java =====
package q;
import java.util.List;
import java.util.concurrent.Callable;
public class J {
  public static class Base {
    public List<String> getSource() { return null; }
    public void setSource(List<String> s) {}
    public void setSource(Object s) {}
    public Base source(Object... s) { return this; }
  }
  public enum Loc { A, B }
  public static class Provider<T> {}
  public static <T> Provider<T> provider(Callable<? extends T> c) { return null; }
  public static class Property<T> { public void convention(Provider<? extends T> p) {} }
}
// ===== file: r12/r12.kt =====
package r12
import q.J
class T : J.Base() { fun a() { source.size } } //~ K46001
fun explicit(j: J.Base) { j.source.size } //~ K46001
// ===== after edit: r12/r12.kt =====
package r12
import q.J
fun wrong(j: J.Base) { j.source().size }
