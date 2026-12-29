CREATE TABLE `users` (`id` bigint NOT NULL, `size` int NOT NULL, `age` bigint NOT NULL);
ALTER TABLE `users` ADD PRIMARY KEY (`id`);
ALTER TABLE `users` MODIFY `id` bigint NOT NULL AUTO_INCREMENT;
ALTER TABLE `users` MODIFY `size` bigint NOT NULL;
ALTER TABLE `users` CHANGE `age` `age` int NOT NULL;
