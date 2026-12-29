; @author kongweiguang
; Highlight query for TSX (TypeScript + JSX, adapted from MIT-licensed tree-sitter-typescript
; and tree-sitter-javascript queries).

; Variables
(identifier) @variable

; Types
(type_identifier) @type
(predefined_type) @type.builtin
(this_type) @type.builtin

(type_alias_declaration
  (type_identifier) @type)
(interface_declaration
  (type_identifier) @type)
(class_declaration
  (type_identifier) @type)
(extends_clause
  value: (identifier) @type)
(extends_type_clause
  type: (type_identifier) @type)
(implements_clause
  (type_identifier) @type)

; Properties
(property_identifier) @property
(shorthand_property_identifier) @property
(shorthand_property_identifier_pattern) @property
(private_property_identifier) @property

; Functions and methods
(call_expression
  function: (identifier) @function)
(call_expression
  function: (member_expression
    property: [
      (property_identifier)
      (private_property_identifier)
    ] @function.method))
(function_expression
  name: (identifier) @function)
(function_declaration
  name: (identifier) @function)
(method_definition
  name: [
    (property_identifier)
    (private_property_identifier)
  ] @function.method)
(variable_declarator
  name: (identifier) @function
  value: [
    (function_expression)
    (arrow_function)
  ])
(new_expression
  constructor: (identifier) @type)

; Constants
([
  (identifier)
  (shorthand_property_identifier)
  (shorthand_property_identifier_pattern)
] @constant
 (#match? @constant "^_*[A-Z][A-Z\\d_]*$"))

; Parameters
(required_parameter
  (identifier) @variable.parameter)
(optional_parameter
  (identifier) @variable.parameter)
(arrow_function
  parameter: (identifier) @variable.parameter)

; JSX
(jsx_opening_element
  name: (identifier) @tag
  (#match? @tag "^[a-z][^.]*$"))
(jsx_closing_element
  name: (identifier) @tag
  (#match? @tag "^[a-z][^.]*$"))
(jsx_self_closing_element
  name: (identifier) @tag
  (#match? @tag "^[a-z][^.]*$"))
(jsx_opening_element
  name: (identifier) @type
  (#match? @type "^[A-Z]"))
(jsx_closing_element
  name: (identifier) @type
  (#match? @type "^[A-Z]"))
(jsx_self_closing_element
  name: (identifier) @type
  (#match? @type "^[A-Z]"))
(jsx_attribute
  (property_identifier) @attribute)
(jsx_opening_element
  ["<" ">"] @punctuation.bracket)
(jsx_closing_element
  ["</" ">"] @punctuation.bracket)
(jsx_self_closing_element
  ["<" "/>"] @punctuation.bracket)

; Literals
(this) @variable.builtin
(super) @variable.builtin

[
  (null)
  (undefined)
  (true)
  (false)
] @constant.builtin

(comment) @comment
(hash_bang_line) @comment

[
  (string)
  (template_string)
  (template_literal_type)
] @string
(escape_sequence) @string.escape
(regex) @string.special
(number) @number

; Tokens
[
  ";"
  "?."
  "."
  ","
  ":"
  "?"
] @punctuation.delimiter

[
  "..."
  "-"
  "--"
  "-="
  "+"
  "++"
  "+="
  "*"
  "*="
  "**"
  "**="
  "/"
  "/="
  "%"
  "%="
  "<"
  "<="
  "<<"
  "<<="
  "="
  "=="
  "==="
  "!"
  "!="
  "!=="
  "=>"
  ">"
  ">="
  ">>"
  ">>="
  ">>>"
  ">>>="
  "~"
  "^"
  "&"
  "|"
  "^="
  "&="
  "|="
  "&&"
  "||"
  "??"
  "&&="
  "||="
  "??="
] @operator

[
  "("
  ")"
  "["
  "]"
  "{"
  "}"
] @punctuation.bracket

(type_arguments
  "<" @punctuation.bracket
  ">" @punctuation.bracket)
(type_parameters
  "<" @punctuation.bracket
  ">" @punctuation.bracket)

(template_substitution
  "${" @punctuation.special
  "}" @punctuation.special) @embedded

(decorator
  "@" @attribute)

; Keywords
[
  "abstract"
  "as"
  "async"
  "await"
  "break"
  "case"
  "catch"
  "class"
  "const"
  "continue"
  "debugger"
  "declare"
  "default"
  "delete"
  "do"
  "else"
  "enum"
  "export"
  "extends"
  "finally"
  "for"
  "from"
  "function"
  "get"
  "if"
  "implements"
  "import"
  "in"
  "infer"
  "instanceof"
  "interface"
  "is"
  "keyof"
  "let"
  "module"
  "namespace"
  "new"
  "of"
  "override"
  "private"
  "protected"
  "public"
  "readonly"
  "return"
  "satisfies"
  "set"
  "static"
  "switch"
  "target"
  "throw"
  "try"
  "type"
  "typeof"
  "using"
  "var"
  "void"
  "while"
  "with"
  "yield"
] @keyword

(predefined_type
  "void" @type.builtin)
