//! tests: J33044 class-name-operand-under-proc-none
//! options: -proc:none -processor p.Any Use
//! compilation: J33044
//! verdict: javac 27.0.1.1 reject h=41b5ef86ef9cbe43 compiler.err.proc.no.explicit.annotation.processing.requested@0:0
// ===== file: classpath/procs/p/Any.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes("*")
public class Any extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return false;
    }
}
// ===== file: Use.java =====
class Use {
}
