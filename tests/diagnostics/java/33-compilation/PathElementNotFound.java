//! tests: J33055 missing-path-element-under-xlint-path
//! xlint: path
//! options: -processorpath /nonexistent/vlie-path-element
//! compilation: J33055
//! verdict: javac 27.0.1.1 accept h=c44946e8075b8faa compiler.warn.path.element.not.found@0:0
class MissingPathElement {
}
