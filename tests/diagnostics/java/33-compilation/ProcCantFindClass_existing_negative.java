//! release: 25
//! tests: J33045 class-name-operands-that-name-classes
//! options: -processor p.Any -proc:only Use java.util.Map$Entry
//! expect: none
//! verdict: javac 25.0.5 accept h=3508ebcd0792164e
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
