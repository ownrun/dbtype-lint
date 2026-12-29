import { Column, Entity } from "typeorm";
import { IsEmail, IsIn, IsInt, IsString, Length, Matches, Max, MaxLength, Min } from "class-validator";
import { KINDS } from "./kinds";

@Entity("users")
export class User {
  @Column() @IsIn(["new", "gone"]) status: string;
  @Column() @IsIn(KINDS) kind: string;
  @Column() @Length(2, 10) code: string;
  @Column({ nullable: true }) @MaxLength(30, { message: "too long" }) name: string | null;
  @Column() @Matches(/^[a-z]+$/) slug: string;
  @Column("int") @Min(0) age: number;
  @Column("int") @IsInt() @Min(1) @Max(5) level: number;
  @Column() @IsString() @IsEmail() @MaxLength(50) email: string;
}

// The body of a request is no row.
export class Team {
  @MaxLength(99) code: string;
}
