//! tests: J33053 service-provider-without-a-public-no-argument-constructor
//! options: -proc:full
//! compilation: J33053
//! verdict: javac 27.0.1.1 reject h=950cf74865b30c70 compiler.err.proc.bad.config.file@0:0
// ===== file: classpath/procs/p/NeedsCount.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.lang.model.element.TypeElement;

public class NeedsCount extends AbstractProcessor {
    public NeedsCount(int count) {
    }

    @Override
    public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment env) {
        return false;
    }
}
// ===== file: classpath/procs/META-INF/services/javax.annotation.processing.Processor =====
p.NeedsCount
// ===== file: Use.java =====
class Use {
}
