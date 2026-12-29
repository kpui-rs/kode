; @author kongweiguang
; Highlight query for JavaScript and JSX (adapted from MIT-licensed tree-sitter-javascript queries).

; Variables
(identifier) @variable

; Properties
(property_identifier) @property
(shorthand_property_identifier) @property
(shorthand_property_identifier_pattern) @property

; Function and method definitions
(function_expression
  name: (identifier) @function)
(function_declaration
  name: (identifier) @function)
(method_definition
  name: (property_identifier) @function.method)

(pair
  key: (property_identifier) @function.method
  value: [(function_expression) (arrow_function)])

(assignment_expression
  left: (member_expression
    property: (property_identifier) @function.method)
  right: [(function_expression) (arrow_function)])

(variable_declarator
  name: (identifier) @function
  value: [(function_expression) (arrow_function)])

(assignment_expression
  left: (identifier) @function
  right: [(function_expression) (arrow_function)])

; Function and method calls
(call_expression
  function: (identifier) @function)
(call_expression
  function: (member_expression
    property: (property_identifier) @function.method))

; Special identifiers
((identifier) @constructor
 (#match? @constructor "^[A-Z]"))

([
  (identifier)
  (shorthand_property_identifier)
  (shorthand_property_identifier_pattern)
] @constant
 (#match? @constant "^_*[A-Z][A-Z\\d_]+$"))

((identifier) @variable.builtin
 (#any-of? @variable.builtin "arguments" "module" "console" "window" "document" "globalThis"))

((identifier) @function.builtin
 (#eq? @function.builtin "require"))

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
  (true)
  (false)
  (null)
  (undefined)
] @constant.builtin

(comment) @comment
(hash_bang_line) @comment

[
  (string)
  (template_string)
] @string
(escape_sequence) @string.escape

(regex) @string.special
(number) @number

; Tokens
[
  ";"
  (optional_chain)
  "."
  ","
] @punctuation.delimiter

[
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

(template_substitution
  "${" @punctuation.special
  "}" @punctuation.special) @embedded

; Keywords
[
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
  "default"
  "delete"
  "do"
  "else"
  "export"
  "extends"
  "finally"
  "for"
  "from"
  "function"
  "get"
  "if"
  "import"
  "in"
  "instanceof"
  "let"
  "new"
  "of"
  "return"
  "set"
  "static"
  "switch"
  "target"
  "throw"
  "try"
  "typeof"
  "var"
  "void"
  "while"
  "with"
  "yield"
] @keyword
