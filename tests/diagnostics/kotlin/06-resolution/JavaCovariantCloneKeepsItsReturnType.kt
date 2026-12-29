//! verdict: kotlinc 2.4.20 reject h=b63e5074dbe91d27 UNRESOLVED_REFERENCE_WRONG_RECEIVER@62:10
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/p/Node.java =====
package p;

public abstract class Node implements Cloneable {
    @Override
    public Node clone() { return this; }
    public Node shallowClone() { return this; }
}

// ===== file: classpath/lib/p/Element.java =====
package p;

public class Element extends Node {
    @Override
    public Element clone() { return this; }
    @Override
    public Element shallowClone() { return this; }
}

// ===== file: classpath/lib/p/Document.java =====
package p;

public class Document extends Element {
    @Override
    public Document clone() { return this; }
    @Override
    public Document shallowClone() { return this; }
}

// ===== file: q/Rendered.kt =====
package q

import p.Document

internal val Document.rendered: String get() = ""

// ===== file: q/Use.kt =====
package q

import p.Document
import p.Element

fun launch(block: () -> Unit) {}

fun cloned(document: Document) {
    val copy = document.clone()
    launch {
        copy.rendered //~ K46001
    }
}

fun shallow(document: Document) {
    document.shallowClone().rendered //~ K46001
}

fun nearMiss(element: Element) {
    val copy = element.clone()
    copy.rendered //~ K46001
//  ^ K06011
}
