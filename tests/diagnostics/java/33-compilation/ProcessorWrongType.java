//! tests: J33036 named-processor-is-no-processor
//! options: -proc:full -processor p.NotAProcessor
//! compilation: J33036
//! verdict: javac 27.0.1.1 reject h=95dbbcb3d73389f4 compiler.err.proc.processor.wrong.type@0:0
// ===== file: classpath/procs/p/NotAProcessor.java =====
package p;

public class NotAProcessor {
}
// ===== file: Use.java =====
class Use {
}
