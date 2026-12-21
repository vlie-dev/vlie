// ===== file: alpha/Widget.java =====
package alpha;

public class Widget {}

// ===== file: beta/Widget.java =====
package beta;

public class Widget {}

// ===== file: gamma/Widget.java =====
package gamma;

public class Widget {}

// ===== file: DuplicateSingleTypeImport_ThreeImports.java =====
package com.example;

import alpha.Widget;
import beta.Widget;
import gamma.Widget;

class UseWidget {
    Widget w;
}
