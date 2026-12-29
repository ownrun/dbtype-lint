CREATE TABLE `users` (
    `id` bigint NOT NULL,
    `size` bigint NOT NULL,
    `total` bigint NOT NULL,
    `small` int NOT NULL DEFAULT 40000,
    `level` enum('l', 'h') NOT NULL
);
ALTER TABLE `users` ADD PRIMARY KEY (`id`);
ALTER TABLE `users` MODIFY `id` bigint NOT NULL AUTO_INCREMENT;
ALTER TABLE `users` MODIFY `size` int NOT NULL;
ALTER TABLE `users` CHANGE `total` `old_total` int NOT NULL;
ALTER TABLE `users` MODIFY `small` smallint NOT NULL DEFAULT 1;
ALTER TABLE `users` MODIFY `level` enum('low', 'high') NOT NULL;
