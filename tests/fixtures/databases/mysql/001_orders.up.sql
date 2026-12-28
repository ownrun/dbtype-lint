CREATE TABLE `orders` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `state` enum('new','paid') NOT NULL DEFAULT 'new', # renamed later, it's fine
  `size` varchar(10) NOT NULL,
  CHECK (`size` IN ('small')),
  `paid` tinyint(1) NOT NULL CHECK (`paid` IN (0, 1)),
  PRIMARY KEY (`id`),
  KEY `by_state` (`state`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
