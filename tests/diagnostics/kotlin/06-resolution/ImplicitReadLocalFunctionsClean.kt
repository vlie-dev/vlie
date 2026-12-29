//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1321384744fb095d
// ===== file: Bean.java =====
import java.util.List;
public class Bean {
    public List<String> getSource() { return null; }
    public void setSource(List<String> value) {}
    public int source() { return 1; }
}
// ===== file: Use.kt =====
class D {
    val item: String = ""
    val nullable: String? = ""
    fun smartCast() {
        fun nullable(): Int = 1
        if (nullable != null) {
            val read: String = nullable
        }
    }
    fun read(): String {
        fun item(): Int = 1
        val call: Int = item()
        val taken: String = item
        val nested = object {
            fun read(): String = item
            fun call(): Int = item()
        }
        return taken + nested.read()
    }
}
class Child : Bean() {
    fun read() {
        fun source(): Int = 1
        val call: Int = source()
        val taken: List<String>? = source
        source = mutableListOf("a")
        val nested = object {
            fun read(): List<String>? = source
            fun call(): Int = source()
        }
    }
}
