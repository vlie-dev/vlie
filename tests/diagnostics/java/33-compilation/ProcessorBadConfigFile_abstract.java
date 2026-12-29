//! tests: J33053 service-provider-that-cannot-be-instantiated
//! options: -proc:full
//! compilation: J33053
//! verdict: javac 27.0.1.1 reject h=9552a30048141dfb compiler.err.proc.bad.config.file@0:0
// ===== file: classpath/procs/p/Partial.java =====
package p;

import javax.annotation.processing.AbstractProcessor;

public abstract class Partial extends AbstractProcessor {
    public Partial() {
    }
}
// ===== file: classpath/procs/META-INF/services/javax.annotation.processing.Processor =====
p.Partial
// ===== file: Use.java =====
class Use {
}
