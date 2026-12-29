import { Column, Entity } from "typeorm";

@Entity("plans")
export class OldPlan {
  @Column() code: string;
}
