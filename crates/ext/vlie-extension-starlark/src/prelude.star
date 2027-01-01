# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

# The constructors every processor plugin sees (SPC-0330). Each returns a
# plain struct tagged by `member` or `kind`, which the engine checks and
# converts when the plugin returns it.

def plugin(annotations, members, local_types = {}, helpers = [], stripped_elements = [], sneaky_throws_annotations = []):
    return struct(annotations = annotations, members = members, local_types = local_types, helpers = helpers, stripped_elements = stripped_elements, sneaky_throws_annotations = sneaky_throws_annotations)

# The facts of API 1.1 (ADR-0687) and 1.2 (ADR-0688), each tagged by `fact`.

def modify(slot = None, access = None, static = None, final = None, type = None, annotations = [], modality = None):
    return struct(fact = "modify", modality = modality, slot = slot, access = access, static = static, final = final, type = type, annotations = annotations)

def sneaky_throws(slot, types = []):
    return struct(fact = "sneaky_throws", slot = slot, types = types)

def extension_methods(types, suppress_base_methods = True):
    return struct(fact = "extension_methods", types = types, suppress_base_methods = suppress_base_methods)

def delegate(field, types = [], excludes = []):
    return struct(fact = "delegate", field = field, types = types, excludes = excludes)

def report(message, cause = None, error = True, slot = None, annotation = None):
    return struct(fact = "report", message = message, cause = cause, error = error, slot = slot, annotation = annotation)

def report_uses(name, message, error = True):
    return struct(fact = "report_uses", name = name, message = message, error = error)

def annotation(name, values = {}):
    return struct(name = name, values = values)

def class_type(name, args = [], nullable = "unknown"):
    return struct(kind = "class", name = name, args = args, nullable = nullable)

def type_var(name):
    return struct(kind = "class", name = name, args = [], nullable = "unknown")

def primitive_type(name):
    return struct(kind = "primitive", name = name)

def array_type(element, nullable = "unknown"):
    return struct(kind = "array", element = element, nullable = nullable)

def param(name, type, annotations = []):
    return struct(name = name, type = type, annotations = annotations)

def type_param(name, bounds = []):
    return struct(name = name, bounds = bounds)

def method(name, returns, params = [], access = "public", static = False, type_params = [], cause = None, final = False, abstract = False, annotations = []):
    return struct(
        member = "method",
        name = name,
        returns = returns,
        params = params,
        access = access,
        static = static,
        final = final,
        abstract = abstract,
        type_params = type_params,
        annotations = annotations,
        cause = cause,
    )

def constructor(params = [], access = "public", cause = None, annotations = [], assigns = None, origin = None):
    return struct(
        member = "constructor",
        params = params,
        access = access,
        annotations = annotations,
        cause = cause,
        assigns = assigns,
        origin = origin,
    )

def field(name, type, access = "private", static = False, final = False, cause = None, annotations = [], constant = None):
    return struct(
        member = "field",
        name = name,
        type = type,
        access = access,
        static = static,
        final = final,
        annotations = annotations,
        cause = cause,
        constant = constant,
    )

def enum_constant(name, cause = None):
    return struct(member = "enum_constant", name = name, cause = cause)

def nested_class(name, members = [], access = "public", static = True, type_params = [], cause = None, superclass = None, kind = "class", final = False, abstract = False, annotations = [], interfaces = []):
    return struct(
        member = "nested_class",
        name = name,
        kind = kind,
        members = members,
        access = access,
        static = static,
        final = final,
        abstract = abstract,
        type_params = type_params,
        superclass = superclass,
        interfaces = interfaces,
        annotations = annotations,
        cause = cause,
    )

def wildcard_type(bound = None, type = None):
    return struct(kind = "wildcard", bound = bound, type = type)

def function_type(params, ret, receiver = None, suspend = False, kind = "function", nullable = "unknown"):
    return struct(kind = "function", params = params, ret = ret, receiver = receiver, suspend = suspend, function_kind = kind, nullable = nullable)

def property(name, type, access = "public", modality = "final", modifiers = [], annotations = [], mutable = False, receiver = None):
    return struct(member = "property", name = name, type = type, access = access, modality = modality, modifiers = modifiers, annotations = annotations, mutable = mutable, receiver = receiver)

def add_supertype(type):
    return struct(fact = "add_supertype", type = type)

def synthesize_companion(members = []):
    return struct(fact = "synthesize_companion", members = members)

def synthesize_object(name, members = []):
    return struct(fact = "synthesize_object", name = name, members = members)

def synthesize_top_level(declaration):
    return struct(fact = "synthesize_top_level", declaration = declaration)
