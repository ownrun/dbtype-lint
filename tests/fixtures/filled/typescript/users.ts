await db.execute(sql`SELECT id FROM users WHERE a1 = ${id}`);
await db.execute(sql`
  SELECT id FROM users
  WHERE id IN (${ids.map((id) => {
    return id;
  })}) AND a2 = 1`);
await db.query("SELECT id FROM users " + `WHERE a3 = ${id}`);
await db.execute(sql`SELECT id FROM users WHERE name = ${name}`);
await db.execute(sql`SELECT ${columns} FROM users ORDER BY b1`);
await db.execute(sql`SELECT id FROM ${users} WHERE b2 = 1`);
await db.execute(sql`SELECT id FROM users ${join} WHERE b3 = 1`);
