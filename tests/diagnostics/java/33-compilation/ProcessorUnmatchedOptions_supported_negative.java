//! release: 25
//! tests: J33042 option-the-called-processor-supports
//! options: -processor p.Reads -proc:only -AsupportedOption=123
//! expect: none
//! verdict: javac 25.0.5 accept h=e4e3340bf8d63977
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
