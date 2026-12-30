# Languages

[Rust](#rust) · [Go](#go) · [TypeScript](#typescript) · [Java and Kotlin](#java-and-kotlin) · [Python](#python)

For each language, the linter reads three things:

- **Values:** lists such as enums
- **Checks:** code that refuses a value
- **Columns:** fields that belong to a table

Everywhere, test files, `vendor`, `node_modules` and `target` are skipped.

## Rust

```rust
#[derive(sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum Status { Active, Banned }

#[derive(sqlx::FromRow)]
pub struct User { pub status: Status }
```

**Values**

- Enums with the texts of `sqlx`, `diesel-derive-enum`, SeaORM, `strum` or `as_str`
- Enums with numbers, if `#[repr(i16)]` and `TryFrom` agree

**Checks**

- Types such as `struct Slug(String)` with a function that returns `Err` for a bad value, by `if` or `ensure!`
- `nutype`
- `#[validate(...)]` with `length`, `range`, `regex` or `contains`

**Columns**

- Structs of sqlx, Diesel and SeaORM, also with `sqlx(flatten)` and `diesel(embed)`

**Good to know**

- `serde` alone does not count, as it says what JSON gets, and not what the database gets. With a `Display` that writes
  the same texts, it does.
- If `as_str`, `strum` and `serde` do not agree, the enum is `not checked`.
- A type with a public field, or with `Deserialize` and no `serde(try_from)`, can be filled without its check. The
  linter says so.
- `len()` counts bytes, and SQL counts characters. The linter compares ASCII texts then, and says so.

## Go

```go
type Status string

const (
	Active Status = "active"
	Banned Status = "banned"
)

type User struct {
	Status Status `db:"status"`
}
```

**Values**

- The constants of a type, also with `iota`

**Checks**

- A function such as `func NewSlug(s string) (Slug, error)`
- A method `Validate`, `Valid` or `IsValid`
- Tags such as `validate:"oneof=new paid"` and `binding:"max=20"`

**Columns**

- Fields with the tags `db`, `gorm`, `bun`, `boil` or `pg`, also in embedded structs
- A method `TableName` names the table

**Good to know**

- Go can turn any text into a `Status`. If the column has no list either, only the constants that the database refuses
  are reported.
- Not checked: types with a `Value` method that writes other texts, and numbers with a constant such as `StatusCount`,
  which can be a value or not.
- In embedded structs, the table must have all columns of the inner struct, as it can also be for a `JOIN`. With GORM
  and Bun, half of them are enough.

## TypeScript

```ts
type Status = 'active' | 'banned'

interface User {
  status: Status
}
```

**Values**

- Unions, enums, `as const`, `Exclude` and `Extract`
- `z.enum`, and the enums of Drizzle and Prisma

**Checks**

- zod, such as `z.string().min(3)`
- Functions such as `parseSlug(value: string): Slug` and `value is Slug`
- Classes with one value and a check in the constructor
- `class-validator`, on a field of an `@Entity`

**Columns**

- An interface, type or class such as `Order`, `OrderRow` or `OrdersTable`
- Tables of Drizzle, models of Prisma, `@Entity` of TypeORM, and the `Database` interface of Kysely

**Good to know**

- `roleName` fits the column `role_name`.
- `z.object` has columns if its type has the name of the table, as `orderSchema` or `Order` for `orders`.
- For Prisma, give the folder of the schema too: `--typescript src prisma`.
- Not checked: types such as `Uppercase<Status>`, and a `z.object` with `.partial()`, `.omit()` or `.extend()`.

## Java and Kotlin

```java
enum Status { ACTIVE, BANNED }

@Entity
@Table(name = "users")
class User {
    @Enumerated(EnumType.STRING)
    Status status;
}
```

`--java` and `--kotlin` both read both languages. The option only decides the name in the messages.

**Values**

- Enums, by their names, by a value such as `PAID("paid")`, or by `@JsonProperty`

**Checks**

- `@Size`, `@NotBlank`, `@NotEmpty`, `@Pattern`, `@Min`, `@Max`, `@Positive` and `@Negative`
- The constructor of a class with one value, such as `require(value.length <= 20)`

**Columns**

- JPA, with `@Table`, `@Column`, `@MappedSuperclass`, `@Embeddable` and `@AttributeOverride`
- Tables of Exposed
- Other classes, if their name fits the table

**Good to know**

- Without `EnumType.STRING`, JPA stores the positions 0, 1, 2. The messages say `Status by name` or `Status by number`.
- In a Kotlin constructor, only `@field:Size` checks the field, and `@Size` does not.
- `@Query` is read with `nativeQuery = true`. JPQL is skipped.
- An enum can be written in several ways, for example by a converter. The linter takes the one that shares a value with
  the SQL. If none or several do, the column is `not checked`.
- Not read: Room, as Android keeps those tables in the app.

## Python

```python
class Status(enum.Enum):
    ACTIVE = "active"
    BANNED = "banned"

class User(Base):
    __tablename__ = "users"
    status: Mapped[Status]
```

SQLAlchemy and SQLModel store the **names** of an enum, such as `ACTIVE`, and not the values, unless `values_callable`
says so. This is a common surprise. The messages say `Status by name` or `Status by value`.

**Values**

- The classes of `enum`, and `Literal["new", "paid"]`

**Columns**

- SQLAlchemy: classes with `__tablename__`, by `Mapped[...]`, `mapped_column` or `Column`, also from mixins and bases.
  `Table("orders", metadata, ...)`, and `db.Model` of Flask-SQLAlchemy
- SQLModel: classes with `table=True`, also with the fields of their bases
- Django: models, also with the fields of abstract bases

**SQLAlchemy**

- With `{"schema": "auth"}` in `__table_args__`, a model of `auth.users` is not compared with `public.users`.
- If a type of your own or a `type_annotation_map` writes the enum, the linter compares names or values,
  whichever share one with the SQL.

**SQLModel**

- Without `nullable=`, only `Optional` or `| None` allows NULL. A default does not.
- With `sa_column=Column(...)`, nothing else of the field counts.
- A field that a function of your own makes is not compared.

**Django**

- The table is the `db_table`, or the label of the app and the name of the class, such as `shop_order`.
- Django has no rule for `choices` in the database, so they only count if you wrote a `CHECK` or an enum. With
  `blank=True`, the empty text is one of them. The `choices` of a `PositiveIntegerField` do not count.
- For a field class of your own, only its `null=` counts.
- Two models with the same table are for two databases. If only one fits the table, the other one is not compared.

**Not read:** migrations in Python, the checks of Pydantic, and the queries of the Django ORM.
[Set up](setup.md#which-sql-to-give) says what to give instead of the migrations.

## Lengths with emoji

SQL counts characters. `len(s)` in Go counts bytes, and lengths in TypeScript, Java and Kotlin count an emoji twice. Such
a check is `partly` read, unless the texts can only be ASCII.
