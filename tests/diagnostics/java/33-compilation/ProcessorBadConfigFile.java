//! tests: J33053 service-provider-is-no-processor
//! options: -proc:full
//! compilation: J33053
//! verdict: javac 27.0.1.1 reject h=163608b1ba22c705 compiler.err.proc.bad.config.file@0:0
// ===== file: classpath/procs/p/NotAProcessor.java =====
package p;

public class NotAProcessor {
}
// ===== file: classpath/procs/META-INF/services/javax.annotation.processing.Processor =====
p.NotAProcessor
// ===== file: Use.java =====
class Use {
}
