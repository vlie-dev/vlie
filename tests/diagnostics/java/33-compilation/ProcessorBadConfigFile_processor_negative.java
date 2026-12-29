//! release: 25
//! tests: J33053 service-provider-is-a-processor
//! options: -proc:full
//! expect: none
//! verdict: javac 25.0.5 accept h=215a32ed3f0fba3e
// ===== file: classpath/procs/p/Quiet.java =====
package p;

import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedAnnotationTypes("p.Marker")
@SupportedSourceVersion(SourceVersion.RELEASE_25)
public class Quiet extends AbstractProcessor {
    @Override
    public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment env) {
        return false;
    }
}
// ===== file: classpath/procs/META-INF/services/javax.annotation.processing.Processor =====
p.Quiet
// ===== file: Use.java =====
class Use {
}
