//! release: 25
//! tests: J33042 option-no-processor-supports
//! options: -processor p.Reads -proc:only -AunknownOption=123
//! compilation: J33042
//! verdict: javac 25.0.5 accept h=ad8a079e759b4150 compiler.warn.proc.unmatched.processor.options@0:0
// ===== file: classpath/procs/p/Reads.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedOptions;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedSourceVersion(SourceVersion.RELEASE_25)
@SupportedAnnotationTypes("*")
@SupportedOptions({"supportedOption"})
public class Reads extends AbstractProcessor {
    public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {
        return true;
    }
}
// ===== file: Use.java =====
class Use {
}
