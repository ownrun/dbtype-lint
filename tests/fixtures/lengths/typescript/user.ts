import { Column, Entity } from "typeorm";
import { IsEmail, IsIn, Matches, MaxLength, MinLength } from "class-validator";

@Entity("users")
export class User {
  @Column("bigint") id: string;
  @Column() @MaxLength(30) code: string;
  @Column() @MaxLength(20) name: string;
  @Column() @Matches(/^[a-z]{1,40}$/) slug: string;
  @Column() status: "new" | "in_progress";
  @Column() @MinLength(1) title: string;
  @Column() @IsEmail() @MaxLength(50) email: string;
  @Column() nick: string;
  @Column() @MaxLength(500) note: string;
}
