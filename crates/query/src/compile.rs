use super::*;
use ledger::Context;
use parser::{BinaryOp, Expr, ExprKind as K, UnaryOp};
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Op {
    Literal(V),
    Column(usize),
    Unary(UnaryOp),
    Binary(BinaryOp),
    Between,
    Attr(String),
    Item,
    Call(String),
    Aggregate(usize),
}
#[derive(Debug, Clone)]
pub(super) struct Node {
    pub op: Op,
    pub args: Vec<Node>,
    pub ty: String,
    pub pos: usize,
    pub aggregate: bool,
    pub row: bool,
}
impl PartialEq for Node {
    fn eq(&self, b: &Self) -> bool {
        self.op == b.op && self.args == b.args
    }
}
pub(super) struct Aggregate {
    pub name: String,
    pub arg: Node,
    pub ty: String,
}
pub(super) struct Compiler<'a> {
    pub cx: &'a Context<'a>,
    pub columns: &'a [Column],
    pub table: &'a str,
    pub aggregates: Vec<Aggregate>,
    pub projection: bool,
}
pub(super) fn invalid(pos: usize, reason: impl Into<String>) -> Error {
    Error::new("CompilationError", pos, reason)
}
impl Node {
    fn literal(v: V, pos: usize) -> Self {
        Self {
            ty: v.ty().into(),
            op: Op::Literal(v),
            args: vec![],
            pos,
            aggregate: false,
            row: false,
        }
    }
    pub fn column(i: usize, c: &Column, pos: usize) -> Self {
        Self {
            ty: c.datatype.clone(),
            op: Op::Column(i),
            args: vec![],
            pos,
            aggregate: false,
            row: true,
        }
    }
}
impl Compiler<'_> {
    fn column(&mut self, name: &str, pos: usize) -> Result<Node> {
        let Some((i, c)) = self
            .columns
            .iter()
            .enumerate()
            .find(|(_, c)| c.name == name)
        else {
            return Err(invalid(pos, format!("unknown column {name}")));
        };
        Ok(Node::column(i, c, pos))
    }
    pub fn compile(&mut self, e: &Expr) -> Result<Node> {
        let pos = e.pos;
        let mut args = vec![];
        let (op, ty) = match &e.kind {
            K::Null => return Ok(Node::literal(V::Null, pos)),
            K::Bool(b) => return Ok(Node::literal(V::Bool(*b), pos)),
            K::Int(i) => return Ok(Node::literal(V::Int(*i), pos)),
            K::BigInt(i) => return Ok(Node::literal(scalar::normalize_int(i.clone()), pos)),
            K::Decimal(n) => return Ok(Node::literal(V::Dec(n.clone()), pos)),
            K::Date(d) => return Ok(Node::literal(V::Date(*d), pos)),
            K::Quoted(s) if self.columns.iter().any(|c| c.name == *s) => {
                return self.column(s, pos);
            }
            K::Quoted(s) | K::String(s) => return Ok(Node::literal(V::Str(s.clone()), pos)),
            K::Column(name) => return self.column(name, pos),
            K::Placeholder(_) => return Err(Error::new("TypeError", pos, "unbound parameter")),
            K::Index(_) | K::Star => return Err(invalid(pos, "unexpected index or wildcard")),
            K::List(xs) => {
                let mut list = vec![];
                for x in xs {
                    let Op::Literal(v) = self.compile(x)?.op else {
                        return Err(invalid(x.pos, "expected literal"));
                    };
                    list.push(v)
                }
                return Ok(Node::literal(V::List(list), pos));
            }
            K::Subquery(sub) => {
                self.cx.compile_select(sub, self.table, false)?;
                return Err(Error::new(
                    "AttributeError",
                    pos,
                    "subquery outside membership test",
                ));
            }
            K::Unary { op, expr } => {
                args.push(self.compile(expr)?);
                if args[0].ty == "Set" {
                    return Err(Error::new(
                        "AttributeError",
                        pos,
                        "unsupported Set operation",
                    ));
                }
                let ty = scalar::unary_type(*op, &args[0].ty)
                    .ok_or_else(|| invalid(pos, "unsupported unary operand"))?;
                (Op::Unary(*op), ty.to_owned())
            }
            K::Binary { op, left, right } => {
                args.push(self.compile(left)?);
                if let K::Subquery(sub) = &right.kind
                    && matches!(op, BinaryOp::In | BinaryOp::NotIn)
                {
                    let out = self.cx.select(sub, self.table)?;
                    if out.columns.len() != 1 {
                        return Err(invalid(right.pos, "expected one subquery column"));
                    }
                    let v = if out.rows.is_empty() {
                        V::Null
                    } else {
                        V::List(out.rows.into_iter().flatten().collect())
                    };
                    args.push(Node::literal(v, right.pos));
                } else {
                    args.push(self.compile(right)?)
                }
                let ty = scalar::binary_type(*op, &args[0].ty, &args[1].ty).ok_or_else(|| {
                    invalid(
                        pos,
                        format!(
                            "unsupported operator {op:?}({}, {})",
                            args[0].ty, args[1].ty
                        ),
                    )
                })?;
                (Op::Binary(*op), ty.to_owned())
            }
            K::Between { expr, lower, upper } => {
                for x in [expr, lower, upper] {
                    args.push(self.compile(x)?)
                }
                if args.iter().any(|a| a.ty == "object")
                    || args[1..]
                        .iter()
                        .any(|a| scalar::binary_type(BinaryOp::Le, &args[0].ty, &a.ty).is_none())
                {
                    return Err(invalid(pos, "incompatible BETWEEN bounds"));
                }
                (Op::Between, "bool".into())
            }
            K::Attribute { expr, name } => {
                args.push(self.compile(expr)?);
                if args[0].ty == "Set" {
                    return Err(Error::new("TypeError", pos, "unsupported Set operation"));
                }
                let t = tables::attr_type(&args[0].ty, name)
                    .ok_or_else(|| invalid(pos, format!("unknown attribute {name}")))?;
                (Op::Attr(name.clone()), t.into())
            }
            K::Subscript { expr, key } => {
                args.push(self.compile(expr)?);
                if args[0].ty == "Set" {
                    return Err(Error::new("TypeError", pos, "unsupported Set operation"));
                }
                if !matches!(args[0].ty.as_str(), "Metadata" | "dict") {
                    return Err(invalid(pos, "column type is not subscriptable"));
                }
                args.push(match &key.kind {
                    K::String(k) | K::Quoted(k) => Node::literal(V::Str(k.clone()), key.pos),
                    _ => self.compile(key)?,
                });
                (Op::Item, "object".into())
            }
            K::Call { name, args: params } => {
                let star = matches!(params.as_slice(), [Expr { kind: K::Star, .. }]);
                if star && name == "count" {
                    args.push(Node::literal(V::Int(1), pos))
                } else {
                    for x in params {
                        args.push(self.compile(x)?)
                    }
                }
                let ty = if name == "coalesce" {
                    let a = args
                        .first()
                        .ok_or_else(|| Error::new("IndexError", pos, "no arguments"))?;
                    if args.iter().any(|x| x.ty != a.ty) {
                        return Err(invalid(pos, "coalesce requires uniform types"));
                    }
                    a.ty.clone()
                } else {
                    let mut types: Vec<_> = args.iter().map(|n| n.ty.as_str()).collect();
                    if types.contains(&"Set") {
                        return Err(Error::new("AttributeError", pos, "__mro__"));
                    }
                    for t in &mut types {
                        if *t == "Metadata"
                            && !matches!(name.as_str(), "first" | "last" | "min" | "max")
                        {
                            *t = "dict"
                        }
                    }
                    let mut found = signatures::lookup(name, &types).map(str::to_owned);
                    if found.is_none() && types.contains(&"bool") {
                        for t in &mut types {
                            if *t == "bool" {
                                *t = "int"
                            }
                        }
                        found = signatures::lookup(name, &types).map(str::to_owned);
                        if found.is_some() {
                            for arg in &mut args {
                                if arg.ty == "bool" {
                                    let old = std::mem::replace(arg, Node::literal(V::Null, pos));
                                    *arg = Node {
                                        op: Op::Call("int".into()),
                                        ty: "int".into(),
                                        row: old.row,
                                        aggregate: old.aggregate,
                                        pos,
                                        args: vec![old],
                                    }
                                }
                            }
                        }
                    }
                    found
                        .ok_or_else(|| invalid(pos, format!("no matching overload of {name}")))?
                        .to_owned()
                };
                if matches!(
                    name.as_str(),
                    "count" | "sum" | "min" | "max" | "first" | "last"
                ) {
                    if self.projection && args[0].aggregate {
                        return Err(invalid(pos, "nested aggregates"));
                    }
                    let index = self.aggregates.len();
                    self.aggregates.push(Aggregate {
                        name: name.clone(),
                        arg: args.remove(0),
                        ty: ty.clone(),
                    });
                    return Ok(Node {
                        op: Op::Aggregate(index),
                        args,
                        ty,
                        pos,
                        aggregate: true,
                        row: false,
                    });
                }
                match name.as_str() {
                    "has_account" => args.push(self.column("accounts", pos)?),
                    "meta" => args.push(self.column("meta", pos)?),
                    "entry_meta" => args.push(self.column("entry", pos)?),
                    "any_meta" => {
                        args.push(self.column("meta", pos)?);
                        args.push(self.column("entry", pos)?)
                    }
                    _ => {}
                }
                (Op::Call(name.clone()), ty)
            }
        };
        let row = args.iter().any(|a| a.row);
        let aggregate = args.iter().any(|a| a.aggregate);
        if self.projection && row && aggregate {
            return Err(invalid(pos, "mixed aggregates and non-aggregates"));
        }
        let mut node = Node {
            op,
            args,
            ty,
            pos,
            aggregate,
            row,
        };
        if !row && !aggregate {
            let value = node.eval(&eval::Frame::empty(self.cx))?;
            node.op = Op::Literal(value);
            node.args.clear()
        }
        Ok(node)
    }
}
