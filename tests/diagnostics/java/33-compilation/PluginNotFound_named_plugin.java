//! tests: J33024 no-plugin-of-the-name-on-the-class-path
//! options: -Xplugin:Missing
//! compilation: J33024
//! verdict: javac 27.0.1.1 reject h=9333bfb7fe5a4b74 compiler.err.plugin.not.found@0:0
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
