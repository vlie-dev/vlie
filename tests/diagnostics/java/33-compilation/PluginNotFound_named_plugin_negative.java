//! tests: J33024 plugin-of-the-name-on-the-class-path
//! options: -Xplugin:Present
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9828fc21ef1058e7
// ===== file: classpath/plugins/p/Present.java =====
package p;

import com.sun.source.util.JavacTask;
import com.sun.source.util.Plugin;

public class Present implements Plugin {
    public String getName() {
        return "Present";
    }

    public void init(JavacTask task, String... args) {
    }
}
// ===== file: classpath/plugins/META-INF/services/com.sun.source.util.Plugin =====
p.Present
// ===== file: Use.java =====
class Use {
}
