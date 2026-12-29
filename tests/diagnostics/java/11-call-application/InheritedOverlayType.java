//! from: dnsjava/DohResolver.java
//! tests: J11003 inherited-overlay-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0ce72903bf4804d1
// ===== file: base/p/Gate.java =====
// MODULE: :base ->
package p;
import java.util.concurrent.CompletionStage;
public class Gate {
    public final class Ticket {}
    public CompletionStage<Ticket> take() { return null; }
}
// ===== file: base/p/Base.java =====
// MODULE: :base ->
package p;
public class Base {
    protected Gate inherited;
    protected Gate gate() { return inherited; }
}
// ===== file: overlay/p/Gate.java =====
// MODULE: :overlay -> :base
package p;
import java.util.concurrent.CompletionStage;
public class Gate {
    public final class Ticket {}
    public CompletionStage<Ticket> take() { return null; }
    public void open() {}
}
// ===== file: overlay/p/Use.java =====
// MODULE: :overlay -> :base
package p;
import p.Gate.Ticket;
class Use extends Base {
    void consume(Ticket ticket) {}
    void run() { inherited.take().thenAccept(t -> consume(t)); }
    void reopen() { this.gate().open(); gate().take().thenAccept(t -> consume(t)); }
}
